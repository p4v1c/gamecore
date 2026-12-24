//! How a request is read and an error is answered: always `{"detail": "..."}`. Spec 01 §2.1.

use axum::{
    Json,
    body::Bytes,
    extract::{
        FromRequest, FromRequestParts, Request,
        path::ErrorKind,
        rejection::{BytesRejection, PathRejection},
    },
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::foundation::Error;

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, detail) = match self {
            Self::Refused { status, detail } => (status, detail),
            Self::Failed(cause) => {
                log::error!("a request failed: {cause:#}");
                let detail = "GameCore had a problem. Its log says why.".to_owned();
                (StatusCode::INTERNAL_SERVER_ERROR, detail)
            }
        };
        (status, Json(json!({"detail": detail}))).into_response()
    }
}

/// The route of a package that is not written yet.
pub async fn not_ready() -> Error {
    Error::not_ready()
}

/// The JSON body of a request, whatever its content type: addons and scripts often leave it out.
/// Another shape is a 422. For a route whose body may be absent: `JsonBody<Option<T>>`.
pub struct JsonBody<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for JsonBody<T> {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Response> {
        let refuse =
            |refused: BytesRejection| Error::refused(refused.status(), refused.body_text()).into_response();
        let bytes = Bytes::from_request(request, state).await.map_err(refuse)?;
        let text: &[u8] = if bytes.is_empty() { b"null" } else { &bytes };
        serde_json::from_slice(text).map(Self).map_err(|error| {
            Error::invalid(format!("The request is not understood: {error}")).into_response()
        })
    }
}

/// The part of the address after `?`, under the same rule.
pub struct Query<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Error> {
        axum::extract::Query::try_from_uri(&parts.uri)
            .map(|axum::extract::Query(query)| Self(query))
            .map_err(|error| Error::invalid(format!("The request is not understood: {error}")))
    }
}

/// The named parts of the address, under the same rule. One that is not text names nothing: 404.
pub struct Path<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Path<T> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Error> {
        match axum::extract::Path::from_request_parts(parts, state).await {
            Ok(axum::extract::Path(named)) => Ok(Self(named)),
            Err(PathRejection::FailedToDeserializePathParams(fault))
                if matches!(fault.kind(), ErrorKind::InvalidUtf8InPathParam { .. }) =>
            {
                Err(Error::not_found("Not Found"))
            }
            Err(fault) => Err(Error::invalid(format!("The request is not understood: {fault}"))),
        }
    }
}
