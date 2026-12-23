use axum::{
    extract::State,
    routing::{get, post},
    Json, Router,
};
use serde_json::Value;
use std::sync::Arc;

use crate::models::request::UpdateAppDurationRequest;
use crate::plugins::current;
use crate::response::{ApiResult, ApiResponse};
use crate::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/apptimer/duration", post(update_app_duration))
        .route("/api/apptimer/current", get(current_app))
}

async fn update_app_duration(
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateAppDurationRequest>,
) -> ApiResult<()> {
    state.writer.update_app_duration(req).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn current_app(State(state): State<Arc<AppState>>) -> ApiResult<Value> {
    Ok(Json(ApiResponse::ok(
        current::snapshot(&state.plugin_state, &state.pool).await,
    )))
}
