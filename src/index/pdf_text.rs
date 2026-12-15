//! Bounded on-demand PDF extraction from the repository's local checkout.
use super::{documents, references::file, Indexer};
use crate::error::{
    AppError, ERR_ENCRYPTED_OPERATION_DISABLED, ERR_INTERNAL_ERROR, ERR_INVALID_ARGUMENT,
    ERR_MISSING_DEPENDENCY, ERR_RATE_LIMITED,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::env;
use std::fs::File;
use std::future::Future;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio::time::{timeout_at, Instant};

pub(crate) const MAX_PAGES: usize = 8;
const MAX_SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_PROCESS_OUTPUT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 16_384;
const JOB_TIMEOUT: Duration = Duration::from_secs(90);
const PDF_WORKER: &str = include_str!("pdf_worker.py");
static PDF_JOBS: Semaphore = Semaphore::const_new(2);

#[derive(Debug, Deserialize)]
pub(crate) struct PdfTextRequest {
    pub(crate) path: String,
    #[serde(default = "first_page")]
    pub(crate) pages: Vec<u32>,
    #[serde(default)]
    pub(crate) ocr: bool,
    pub(crate) language: Option<String>,
}

fn first_page() -> Vec<u32> {
    vec![1]
}

#[derive(Debug, Serialize)]
pub(crate) struct PdfTextResponse {
    path: String,
    source_sha256: String,
    page_count: u32,
    pages: Vec<PageText>,
}

#[derive(Debug, Serialize)]
struct PageText {
    page: u32,
    text: String,
    method: &'static str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage: Option<&'static str>,
    truncated: bool,
}

#[derive(Deserialize)]
struct WorkerResponse {
    page_count: u32,
    pages: Vec<WorkerPage>,
}

#[derive(Deserialize)]
struct WorkerPage {
    page: u32,
    text: String,
    truncated: bool,
    rendered: bool,
}

struct PdfSnapshot {
    dir: TempDir,
    source_sha256: String,
}

impl Indexer {
    pub(crate) async fn pdf_text(
        &self,
        request: PdfTextRequest,
    ) -> Result<PdfTextResponse, AppError> {
        if self.config().repo_encryption().is_enabled() {
            return Err(AppError::new(
                ERR_ENCRYPTED_OPERATION_DISABLED,
                "PDF extraction requires access to a plaintext repository checkout",
            ));
        }
        let relative = validate_request(&request)?;
        let root = self.repo_root().to_path_buf();
        let indexer = self.clone();
        run_pdf_job(&PDF_JOBS, async move {
            let source = relative.clone();
            let snapshot = tokio::task::spawn_blocking(move || snapshot_source(&indexer, &source))
                .await
                .map_err(|_| {
                    AppError::new(ERR_INTERNAL_ERROR, "PDF source read was interrupted")
                })??;
            extract_pdf(&root, request, relative, snapshot).await
        })
        .await
    }
}

async fn run_pdf_job<T: Send + 'static>(
    jobs: &'static Semaphore,
    job: impl Future<Output = Result<T, AppError>> + Send + 'static,
) -> Result<T, AppError> {
    let slot = jobs
        .try_acquire()
        .map_err(|_| AppError::new(ERR_RATE_LIMITED, "PDF workers are busy. Retry later."))?;
    // Dropping the request detaches the task. The task retains the slot through
    // source copying, extraction and workspace cleanup.
    tokio::spawn(async move {
        let _slot = slot;
        job.await
    })
    .await
    .map_err(|_| AppError::new(ERR_INTERNAL_ERROR, "PDF processing job was interrupted"))?
}

fn validate_request(request: &PdfTextRequest) -> Result<String, AppError> {
    let path = documents::normalized_path(&request.path).map_err(|_| {
        AppError::new(
            ERR_INVALID_ARGUMENT,
            "expected a repository-relative PDF path",
        )
    })?;
    if !Path::new(&path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    {
        return Err(AppError::new(
            ERR_INVALID_ARGUMENT,
            "source must be a PDF file",
        ));
    }
    let pages = &request.pages;
    if pages.is_empty()
        || pages.len() > MAX_PAGES
        || pages.contains(&0)
        || pages.iter().collect::<HashSet<_>>().len() != pages.len()
    {
        return Err(AppError::new(
            ERR_INVALID_ARGUMENT,
            format!("pages must contain 1 to {MAX_PAGES} distinct positive numbers"),
        ));
    }
    if let Some(language) = request.language.as_deref() {
        let valid = language.len() <= 64
            && language.split('+').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            });
        if !request.ocr || !valid {
            return Err(AppError::new(
                ERR_INVALID_ARGUMENT,
                "language requires OCR and must contain language codes joined by '+'",
            ));
        }
    }
    Ok(path)
}

fn snapshot_source(indexer: &Indexer, relative: &str) -> Result<PdfSnapshot, AppError> {
    let path = indexer.repo_root().join(relative);
    let resolved = path
        .canonicalize()
        .map_err(|_| AppError::new(ERR_INVALID_ARGUMENT, "PDF source is unavailable"))?;
    if !documents::location_allowed(indexer, &path)
        || !documents::location_allowed(indexer, &resolved)
    {
        return Err(AppError::new(
            ERR_INVALID_ARGUMENT,
            "PDF source is outside the repository or excluded",
        ));
    }
    let source = file::open_for_read(&resolved)
        .map_err(|_| AppError::new(ERR_INVALID_ARGUMENT, "PDF source is unavailable"))?;
    let source_error = |_| AppError::new(ERR_INTERNAL_ERROR, "could not read PDF source");
    if source.metadata().map_err(source_error)?.len() > MAX_SOURCE_BYTES {
        return Err(source_too_large());
    }
    let mut source = BufReader::new(source);
    let header = source.fill_buf().map_err(source_error)?;
    if !header[..header.len().min(1024)]
        .windows(5)
        .any(|candidate| candidate == b"%PDF-")
    {
        return Err(AppError::new(
            ERR_INVALID_ARGUMENT,
            "Source contains no PDF data. Git LFS originals must be available locally.",
        ));
    }
    let workspace_error = |_| AppError::new(ERR_INTERNAL_ERROR, "could not write PDF workspace");
    let dir = private_workspace().map_err(workspace_error)?;
    let mut snapshot = File::create(dir.path().join("source.pdf")).map_err(workspace_error)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut source = source.take(MAX_SOURCE_BYTES + 1);
    let mut copied = 0;
    loop {
        let length = source.read(&mut buffer).map_err(source_error)?;
        if length == 0 {
            break;
        }
        copied += length as u64;
        if copied > MAX_SOURCE_BYTES {
            return Err(source_too_large());
        }
        digest.update(&buffer[..length]);
        snapshot
            .write_all(&buffer[..length])
            .map_err(workspace_error)?;
    }
    Ok(PdfSnapshot {
        dir,
        source_sha256: hex::encode(digest.finalize()),
    })
}

#[cfg(unix)]
fn private_workspace() -> std::io::Result<TempDir> {
    use std::os::unix::fs::PermissionsExt;

    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
}

#[cfg(not(unix))]
fn private_workspace() -> std::io::Result<TempDir> {
    tempfile::tempdir()
}

fn source_too_large() -> AppError {
    AppError::new(ERR_INVALID_ARGUMENT, "PDF source exceeds the 128 MiB limit")
}

async fn extract_pdf(
    root: &Path,
    request: PdfTextRequest,
    path: String,
    snapshot: PdfSnapshot,
) -> Result<PdfTextResponse, AppError> {
    let deadline = Instant::now() + JOB_TIMEOUT;
    let python = executable(root, "DOCDEX_PDF_PYTHON", &["python3", "python"])?;
    let mut command = Command::new(python);
    command
        .current_dir(snapshot.dir.path())
        .args(["-I", "-B", "-c", PDF_WORKER])
        .arg(if request.ocr { "ocr" } else { "native" })
        .arg(MAX_TEXT_CHARS.to_string())
        .args(request.pages.iter().map(u32::to_string));
    let (status, output) = run_command(command, deadline).await?;
    if !status.success() {
        return Err(match status.code() {
            Some(10) => AppError::new(
                ERR_MISSING_DEPENDENCY,
                "the selected Python installation needs PyMuPDF",
            ),
            Some(11) => AppError::new(ERR_INVALID_ARGUMENT, "PDF requires a password"),
            Some(12) => AppError::new(ERR_INVALID_ARGUMENT, "requested page is outside the PDF"),
            Some(13) => AppError::new(ERR_INVALID_ARGUMENT, "PDF could not be decoded"),
            _ => AppError::new(ERR_INTERNAL_ERROR, "local PDF extractor failed"),
        });
    }
    let worker: WorkerResponse = serde_json::from_slice(&output)
        .map_err(|_| AppError::new(ERR_INTERNAL_ERROR, "invalid response from PDF extractor"))?;
    if !worker
        .pages
        .iter()
        .map(|page| page.page)
        .eq(request.pages.iter().copied())
        || request.pages.iter().any(|page| *page > worker.page_count)
    {
        return Err(AppError::new(
            ERR_INTERNAL_ERROR,
            "PDF extractor returned unexpected pages",
        ));
    }
    let tesseract = if request.ocr && worker.pages.iter().any(|page| page.rendered) {
        Some(executable(root, "DOCDEX_TESSERACT", &["tesseract"])?)
    } else {
        None
    };
    let mut pages = Vec::with_capacity(worker.pages.len());
    for page in worker.pages {
        let (text, truncated, method) = match tesseract.as_deref().filter(|_| page.rendered) {
            Some(program) => {
                let (text, truncated) = ocr_page(
                    program,
                    snapshot.dir.path(),
                    page.page,
                    request.language.as_deref().unwrap_or("eng"),
                    deadline,
                )
                .await?;
                (text, truncated, "ocr")
            }
            None => (page.text, page.truncated, "native_text"),
        };
        let extracted = !text.is_empty();
        pages.push(PageText {
            page: page.page,
            text,
            method,
            status: if extracted { "extracted" } else { "no_text" },
            stage: extracted.then_some("extracted_text"),
            truncated,
        });
    }
    Ok(PdfTextResponse {
        path,
        source_sha256: snapshot.source_sha256,
        page_count: worker.page_count,
        pages,
    })
}

async fn ocr_page(
    program: &Path,
    directory: &Path,
    page: u32,
    language: &str,
    deadline: Instant,
) -> Result<(String, bool), AppError> {
    let mut command = Command::new(program);
    command
        .current_dir(directory)
        .env("OMP_THREAD_LIMIT", "1")
        .arg(format!("page-{page}.png"))
        .args(["stdout", "-l", language]);
    let (status, output) = run_command(command, deadline).await?;
    if !status.success() {
        return Err(AppError::new(
            ERR_INTERNAL_ERROR,
            "Local OCR failed. Check the selected Tesseract language data.",
        ));
    }
    let text = std::str::from_utf8(&output)
        .map_err(|_| AppError::new(ERR_INTERNAL_ERROR, "local OCR did not return UTF-8"))?
        .trim();
    Ok(match text.char_indices().nth(MAX_TEXT_CHARS) {
        Some((offset, _)) => (text[..offset].to_owned(), true),
        None => (text.to_owned(), false),
    })
}

fn executable(root: &Path, setting: &str, names: &[&str]) -> Result<PathBuf, AppError> {
    let found = match env::var_os(setting) {
        Some(override_path) => trusted_executable(root, Path::new(&override_path)),
        None => env::var_os("PATH").and_then(|path| {
            env::split_paths(&path).find_map(|dir| {
                names.iter().find_map(|name| {
                    let mut candidate = dir.join(name);
                    if cfg!(windows) {
                        candidate.set_extension("exe");
                    }
                    trusted_executable(root, &candidate)
                })
            })
        }),
    };
    found.ok_or_else(|| {
        AppError::new(
            ERR_MISSING_DEPENDENCY,
            format!(
                "Local PDF dependency unavailable. Set {setting} to an absolute executable path."
            ),
        )
    })
}

fn trusted_executable(root: &Path, path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let parent = path.parent()?.canonicalize().ok()?;
    let target = path.canonicalize().ok()?;
    let metadata = target.metadata().ok()?;
    if !metadata.is_file()
        || metadata.len() == 0
        || parent.starts_with(root)
        || target.starts_with(root)
    {
        return None;
    }
    // Invoking the symlink is what selects a Python virtual environment.
    Some(path.to_path_buf())
}

async fn run_command(
    mut command: Command,
    deadline: Instant,
) -> Result<(ExitStatus, Vec<u8>), AppError> {
    let timeout = || AppError::new(ERR_INTERNAL_ERROR, "local PDF processing timed out");
    if Instant::now() >= deadline {
        return Err(timeout());
    }
    let mut child = command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            AppError::new(
                ERR_MISSING_DEPENDENCY,
                "could not launch local PDF dependency",
            )
        })?;
    let stdout = child.stdout.take().ok_or_else(|| {
        AppError::new(
            ERR_INTERNAL_ERROR,
            "could not read output from local PDF dependency",
        )
    })?;
    let mut output = Vec::new();
    let result = timeout_at(deadline, async {
        stdout
            .take(MAX_PROCESS_OUTPUT_BYTES + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| AppError::new(ERR_INTERNAL_ERROR, "could not read local PDF output"))?;
        if output.len() as u64 > MAX_PROCESS_OUTPUT_BYTES {
            return Err(AppError::new(
                ERR_INTERNAL_ERROR,
                "local PDF output exceeded its limit",
            ));
        }
        child.wait().await.map_err(|_| {
            AppError::new(
                ERR_INTERNAL_ERROR,
                "could not wait for local PDF dependency",
            )
        })
    })
    .await
    .unwrap_or_else(|_| Err(timeout()));
    match result {
        Ok(status) => Ok((status, output)),
        Err(error) => {
            // Reap the child before releasing files it may still have open.
            let _ = child.kill().await;
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(unix)]
    #[test]
    fn pdf_workspace_is_created_with_owner_only_permissions() -> anyhow::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let workspace = private_workspace()?;
        assert_eq!(
            workspace.path().metadata()?.permissions().mode() & 0o777,
            0o700
        );
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_requests_keep_slots_during_copy_and_extraction() -> anyhow::Result<()> {
        use tokio::sync::oneshot;
        use tokio::time::timeout;

        static SLOTS: Semaphore = Semaphore::const_new(2);
        let wait = Duration::from_secs(10);
        let mut requests = Vec::new();
        let mut copy_releases = Vec::new();
        let mut extraction_started = Vec::new();
        let mut extraction_releases = Vec::new();

        for _ in 0..2 {
            let (copy_started, wait_for_copy) = oneshot::channel();
            let (release_copy, copy_release) = oneshot::channel();
            let (started, wait_for_extraction) = oneshot::channel();
            let (release_extraction, extraction_release) = oneshot::channel();
            requests.push(tokio::spawn(run_pdf_job(&SLOTS, async move {
                tokio::task::spawn_blocking(move || {
                    let _ = copy_started.send(());
                    let _ = copy_release.blocking_recv();
                })
                .await
                .expect("copy task finishes");
                let _ = started.send(());
                let _ = extraction_release.await;
                Ok(())
            })));
            timeout(wait, wait_for_copy).await??;
            copy_releases.push(release_copy);
            extraction_started.push(wait_for_extraction);
            extraction_releases.push(release_extraction);
        }

        for request in requests {
            request.abort();
            assert!(request.await.unwrap_err().is_cancelled());
        }
        let refused = run_pdf_job(&SLOTS, async { Ok(()) }).await.unwrap_err();
        assert_eq!(refused.code, ERR_RATE_LIMITED);

        for release in copy_releases {
            release.send(()).expect("copy continues after cancellation");
        }
        for started in extraction_started {
            timeout(wait, started).await??;
        }
        let refused = run_pdf_job(&SLOTS, async { Ok(()) }).await.unwrap_err();
        assert_eq!(refused.code, ERR_RATE_LIMITED);

        for release in extraction_releases {
            release
                .send(())
                .expect("extraction continues after cancellation");
        }
        let _slots = timeout(wait, SLOTS.acquire_many(2)).await??;
        Ok(())
    }

    #[test]
    fn pdf_request_defaults_to_native_text_on_page_one() -> anyhow::Result<()> {
        let request: PdfTextRequest = serde_json::from_value(json!({"path": "./Register.PDF"}))?;
        assert_eq!(validate_request(&request)?, "Register.PDF");
        assert_eq!(request.pages, [1]);
        assert!(!request.ocr);
        assert!(request.language.is_none());
        Ok(())
    }

    #[test]
    fn pdf_request_rejects_bad_page_lists_paths_and_ocr_languages() -> anyhow::Result<()> {
        for value in [
            json!({"path": "../register.pdf"}),
            json!({"path": "register.txt"}),
            json!({"path": "register.pdf", "pages": []}),
            json!({"path": "register.pdf", "pages": [0]}),
            json!({"path": "register.pdf", "pages": [2, 2]}),
            json!({"path": "register.pdf", "pages": [1, 2, 3, 4, 5, 6, 7, 8, 9]}),
            json!({"path": "register.pdf", "language": "ron"}),
            json!({"path": "register.pdf", "ocr": true, "language": "eng+-x"}),
        ] {
            let request = serde_json::from_value(value)?;
            assert_eq!(
                validate_request(&request).unwrap_err().code,
                ERR_INVALID_ARGUMENT
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn pdf_worker_keeps_python_environment_symlink_outside_checkout() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let parent = fixture.path().canonicalize()?;
        let checkout = parent.join("repo");
        std::fs::create_dir(&checkout)?;
        let installed = parent.join("installed-python");
        std::fs::write(&installed, "interpreter")?;
        let external = parent.join("python");
        std::os::unix::fs::symlink(&installed, &external)?;
        assert_eq!(trusted_executable(&checkout, &external), Some(external));

        let repo_local = checkout.join("python");
        std::os::unix::fs::symlink(&installed, &repo_local)?;
        assert!(trusted_executable(&checkout, &repo_local).is_none());
        Ok(())
    }
}
