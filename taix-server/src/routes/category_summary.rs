use axum::{
    extract::{Path, Query, State},
    routing::get,
    Json, Router,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use std::sync::Arc;

use crate::models::category_summary::{CategoryMemberModel, CategorySummaryModel};
use crate::response::{ApiResult, ApiResponse};
use crate::services::category_summary::CategorySummaryService;
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryQuery {
    start: NaiveDateTime,
    end: NaiveDateTime,
    /// 上一等长周期起点，用于环比。可选，缺省则不计算环比。
    prev_start: Option<NaiveDateTime>,
    /// 上一等长周期终点。
    prev_end: Option<NaiveDateTime>,
    #[serde(default)]
    with_members: bool,
    /// 成员行内嵌完整应用/站点模型
    #[serde(default)]
    with_models: bool,
    timezone: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/category/app/:id/summary",
            get(get_app_category_summary),
        )
        .route(
            "/api/category/web/:id/summary",
            get(get_web_category_summary),
        )
        .route(
            "/api/category/app/:id/members",
            get(get_app_category_members),
        )
        .route(
            "/api/category/web/:id/members",
            get(get_web_category_members),
        )
}

async fn get_app_category_summary(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<CategorySummaryModel> {
    let mut data = CategorySummaryService::get_app_category_summary(
        &state.pool,
        id,
        q.start.date(),
        q.end.date(),
        q.prev_start.map(|d| d.date()),
        q.prev_end.map(|d| d.date()),
        &q.timezone,
        &state.config_service,
    )
    .await?;
    attach_members(&state, id, &q, &mut data, true).await?;
    Ok(Json(ApiResponse::ok(data)))
}

async fn get_web_category_summary(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<CategorySummaryModel> {
    let mut data = CategorySummaryService::get_web_category_summary(
        &state.pool,
        id,
        q.start.date(),
        q.end.date(),
        q.prev_start.map(|d| d.date()),
        q.prev_end.map(|d| d.date()),
        &q.timezone,
        &state.config_service,
    )
    .await?;
    attach_members(&state, id, &q, &mut data, false).await?;
    Ok(Json(ApiResponse::ok(data)))
}

async fn attach_members(
    state: &AppState,
    id: i64,
    q: &SummaryQuery,
    data: &mut CategorySummaryModel,
    is_app: bool,
) -> Result<(), crate::error::AppError> {
    if !q.with_members {
        return Ok(());
    }
    let member_start = q
        .start
        .date()
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| crate::error::AppError::Business("无效的成员查询开始时间".to_string()))?;
    let member_end = q
        .end
        .date()
        .succ_opt()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .ok_or_else(|| crate::error::AppError::Business("结束日期超出支持范围".to_string()))?;
    let members = if is_app {
        CategorySummaryService::get_app_category_members(
            &state.pool,
            id,
            member_start,
            member_end,
            &q.timezone,
            &state.config_service,
            q.with_models,
        )
        .await?
    } else {
        CategorySummaryService::get_web_category_members(
            &state.pool,
            id,
            member_start,
            member_end,
            &q.timezone,
            &state.config_service,
            q.with_models,
        )
        .await?
    };
    data.members = Some(members);
    Ok(())
}

async fn get_app_category_members(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<Vec<CategoryMemberModel>> {
    let data = CategorySummaryService::get_app_category_members(
        &state.pool,
        id,
        q.start,
        q.end,
        &q.timezone,
        &state.config_service,
        q.with_models,
    )
    .await?;
    Ok(Json(ApiResponse::ok(data)))
}

async fn get_web_category_members(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<Vec<CategoryMemberModel>> {
    let data = CategorySummaryService::get_web_category_members(
        &state.pool,
        id,
        q.start,
        q.end,
        &q.timezone,
        &state.config_service,
        q.with_models,
    )
    .await?;
    Ok(Json(ApiResponse::ok(data)))
}
