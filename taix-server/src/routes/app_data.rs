use axum::{
    extract::{Path, State},
    routing::get,
    Json, Router,
};
use std::sync::Arc;

use crate::models::app::AppModel;
use crate::models::request::{CreateAppRequest, UpdateAppRequest};
use crate::response::{ApiResult, ApiResponse};
use crate::services::app_data::AppDataService;
use crate::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/appdata", get(get_all_apps).post(create_app))
        .route("/api/appdata/:id", get(get_app).put(update_app))
        .route("/api/appdata/by-name/:name", get(get_app_by_name))
        .route("/api/appdata/by-category/:categoryId", get(get_apps_by_category))
}

async fn get_all_apps(State(state): State<Arc<AppState>>) -> ApiResult<Vec<AppModel>> {
    Ok(Json(ApiResponse::ok(
        AppDataService::get_all_apps(&state.pool).await?,
    )))
}

async fn get_app(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> ApiResult<Option<AppModel>> {
    Ok(Json(ApiResponse::ok(
        AppDataService::get_app(&state.pool, id).await?,
    )))
}

async fn get_app_by_name(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> ApiResult<Option<AppModel>> {
    Ok(Json(ApiResponse::ok(
        AppDataService::get_app_by_name(&state.pool, &name).await?,
    )))
}

async fn create_app(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateAppRequest>,
) -> ApiResult<AppModel> {
    Ok(Json(ApiResponse::ok(state.writer.create_app(req).await?)))
}

async fn update_app(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateAppRequest>,
) -> ApiResult<()> {
    state.writer.update_app(id, req).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn get_apps_by_category(
    State(state): State<Arc<AppState>>,
    Path(category_id): Path<i64>,
) -> ApiResult<Vec<AppModel>> {
    Ok(Json(ApiResponse::ok(
        AppDataService::get_apps_by_category(&state.pool, category_id).await?,
    )))
}
