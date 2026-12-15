use axum::{
    extract::{Json, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use crate::auth::RepoOperation;
use crate::http_api::app_error_response;
use crate::index::pdf_text::PdfTextRequest;
use crate::search::{authorize_encrypted_repo_http, AppState};

#[derive(Deserialize)]
pub(crate) struct Request {
    repo_id: Option<String>,
    #[serde(flatten)]
    input: PdfTextRequest,
}

pub(crate) async fn extract(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<Request>,
) -> Response {
    let repo = match super::shared::resolve_repo_request(
        &state,
        &headers,
        None,
        request.repo_id.as_deref(),
        false,
    ) {
        Ok(repo) => repo,
        Err(response) => return response,
    };
    if let Err(response) = authorize_encrypted_repo_http(
        &state,
        &headers,
        &repo,
        RepoOperation::Open,
        None,
        "/v1/documents/pdf-text",
    )
    .await
    {
        return response;
    }
    match repo.indexer.pdf_text(request.input).await {
        Ok(result) => Json(result).into_response(),
        Err(error) => app_error_response(&error),
    }
}
