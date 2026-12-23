use axum::{
    extract::{Path, State},
    routing::get,
    Json, Router,
};
use std::sync::Arc;

use crate::models::category::CategoryModel;
use crate::models::request::{ApplyMatchRequest, CreateCategoryRequest, UpdateCategoryRequest};
use crate::response::{ApiResult, ApiResponse};
use crate::services::category::CategoryService;
use crate::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/category", get(get_categories).post(create_category))
        .route(
            "/api/category/:id",
            get(get_category).put(update_category).delete(delete_category),
        )
        .route("/api/category/:id/restore", axum::routing::post(restore_system_category))
        .route(
            "/api/category/apply-directory-match",
            axum::routing::post(apply_directory_match),
        )
}

async fn get_categories(State(state): State<Arc<AppState>>) -> ApiResult<Vec<CategoryModel>> {
    Ok(Json(ApiResponse::ok(
        CategoryService::get_categories(&state.pool).await?,
    )))
}

async fn get_category(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> ApiResult<Option<CategoryModel>> {
    Ok(Json(ApiResponse::ok(
        CategoryService::get_category(&state.pool, id).await?,
    )))
}

async fn create_category(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateCategoryRequest>,
) -> ApiResult<CategoryModel> {
    Ok(Json(ApiResponse::ok(
        state.writer.create_category(req).await?,
    )))
}

async fn update_category(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateCategoryRequest>,
) -> ApiResult<()> {
    state.writer.update_category(id, req).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn restore_system_category(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> ApiResult<CategoryModel> {
    Ok(Json(ApiResponse::ok(
        state.writer.restore_system_category(id).await?,
    )))
}

async fn delete_category(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> ApiResult<()> {
    state.writer.delete_category(id).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn apply_directory_match(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ApplyMatchRequest>,
) -> ApiResult<usize> {
    Ok(Json(ApiResponse::ok(
        state.writer.apply_directory_match(req.patterns).await?,
    )))
}
