use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::error::AppError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
}

impl<T> ApiResponse<T> {
    pub fn ok(data: T) -> Self {
        Self {
            code: 0,
            message: "success".to_string(),
            data: Some(data),
        }
    }

    pub fn error(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

impl ApiResponse<()> {
    pub fn empty() -> Self {
        Self {
            code: 0,
            message: "success".to_string(),
            data: Some(()),
        }
    }

    pub fn ok_empty() -> Self {
        Self::empty()
    }
}

/// 统一业务错误：保持现有协议（HTTP 200 + body.code）不变，避免破坏客户端。
#[derive(Debug, Clone)]
pub struct ApiError {
    pub code: i32,
    pub message: String,
}

impl ApiError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn business(message: impl Into<String>) -> Self {
        Self::new(400, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(500, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(409, message)
    }
}

impl From<AppError> for ApiError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::Business(msg) => {
                tracing::warn!(target: "taix_server::api", "business error: {}", msg);
                Self::business(msg)
            }
            AppError::Database(err) => {
                tracing::error!(target: "taix_server::api", "database error: {}", err);
                Self::internal("服务器内部错误")
            }
            AppError::Io(err) => {
                tracing::error!(target: "taix_server::api", "io error: {}", err);
                Self::internal("服务器内部错误")
            }
            AppError::Internal(msg) => {
                tracing::error!(target: "taix_server::api", "internal error: {}", msg);
                Self::internal("服务器内部错误")
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = Json(ApiResponse::<()>::error(self.code, self.message));
        (StatusCode::OK, body).into_response()
    }
}

pub type ApiResult<T> = Result<Json<ApiResponse<T>>, ApiError>;

pub fn ok<T>(data: T) -> ApiResult<T> {
    Ok(Json(ApiResponse::ok(data)))
}

pub fn ok_empty() -> ApiResult<()> {
    Ok(Json(ApiResponse::ok_empty()))
}
