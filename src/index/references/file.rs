use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(all(unix, not(target_vendor = "apple")))]
const FD_DIRECTORY: &str = "/proc/self/fd";

#[cfg(all(unix, not(target_vendor = "apple")))]
pub(super) fn check_isolation() -> io::Result<()> {
    // Test handle resolution itself, including readlink permissions, once per lookup.
    let directory = File::open(FD_DIRECTORY)?;
    opened_path(&directory).map(|_| ())
}

#[cfg(any(windows, all(unix, target_vendor = "apple")))]
pub(super) fn check_isolation() -> io::Result<()> {
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub(super) fn check_isolation() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(any(unix, windows))]
pub(in crate::index) fn open_for_read(path: &Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK | nix::libc::O_NOCTTY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    verify_opened_file(&file, path)?;
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
pub(in crate::index) fn open_for_read(_: &Path) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(any(unix, windows))]
fn verify_opened_file(file: &File, expected: &Path) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other(
            "reference candidate is not a regular file",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("reference candidate is a reparse point"));
        }
    }
    // Validate the opened handle before reading. Re-resolving the candidate name
    // could refer to a replacement instead of the file that would be read.
    if opened_path(file)? != expected {
        return Err(io::Error::other(
            "reference candidate resolved to another path",
        ));
    }
    Ok(())
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn opened_path(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(Path::new(FD_DIRECTORY).join(file.as_raw_fd().to_string()))
}

#[cfg(all(unix, target_vendor = "apple"))]
fn opened_path(file: &File) -> io::Result<PathBuf> {
    use nix::libc;
    use std::ffi::{CStr, OsStr};
    use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};

    let mut path = [0u8; libc::PATH_MAX as usize];
    // F_GETPATH writes at most MAXPATHLEN bytes to the supplied buffer.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, path.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let path = CStr::from_bytes_until_nul(&path).map_err(io::Error::other)?;
    Ok(PathBuf::from(OsStr::from_bytes(path.to_bytes())))
}

#[cfg(windows)]
fn opened_path(file: &File) -> io::Result<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED,
    };

    let mut name = vec![0u16; 512];
    loop {
        // The API writes at most name.len() UTF-16 code units for this live handle.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle() as _,
                name.as_mut_ptr(),
                name.len() as u32,
                FILE_NAME_NORMALIZED,
            )
        } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < name.len() {
            return Ok(PathBuf::from(OsString::from_wide(&name[..length])));
        }
        name.resize(length + 1, 0);
    }
}

#[cfg(all(test, any(windows, target_os = "linux", target_vendor = "apple")))]
mod tests {
    use super::*;

    #[test]
    fn refuses_a_handle_opened_outside_the_repository() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let repo = fixture.path().canonicalize()?.join("repo");
        std::fs::create_dir_all(repo.join("nested"))?;
        let candidate = repo.join("nested/candidate.txt");
        std::fs::write(&candidate, "inside")?;
        let outside = fixture.path().join("candidate.txt");
        std::fs::write(&outside, "outside")?;

        open_for_read(&candidate)?;
        // Simulate a redirect between the path check and open by supplying the
        // resulting handle, while the expected repository path still exists.
        assert!(verify_opened_file(&File::open(outside)?, &candidate).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_candidate_under_a_redirected_directory() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path().canonicalize()?;
        let repo = root.join("repo");
        let outside = root.join("outside");
        std::fs::create_dir(&repo)?;
        std::fs::create_dir(&outside)?;
        std::fs::write(outside.join("candidate.txt"), "outside")?;
        std::os::unix::fs::symlink(&outside, repo.join("nested"))?;

        assert!(open_for_read(&repo.join("nested/candidate.txt")).is_err());
        Ok(())
    }
}
