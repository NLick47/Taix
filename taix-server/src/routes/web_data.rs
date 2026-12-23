use axum::{
    extract::{Path, Query, State},
    routing::{delete, get, post},
    Json, Router,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use std::sync::Arc;

use crate::models::log::{ColumnDataModel, InfrastructureDataModel};
use crate::models::query::DateRangeQuery;
use crate::models::request::{
    AddUrlBrowseTimeRequest, ApplyMatchRequest, UpdateSitesCategoryRequest,
};
use crate::models::web::{WebBrowseLogModel, WebSiteCategoryModel, WebSiteModel};
use crate::response::{ApiResult, ApiResponse};
use crate::services::web_data::WebDataService;
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SiteDateRangeQuery {
    start: NaiveDateTime,
    end: NaiveDateTime,
    #[serde(default = "crate::models::query::default_neg")]
    take: i64,
    #[serde(default = "crate::models::query::default_neg")]
    skip: i64,
    #[serde(default, deserialize_with = "crate::models::request::deserialize_bool_insensitive")]
    is_time: bool,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CategoryQuery {
    #[serde(default)]
    category_id: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClearWebQuery {
    start: Option<NaiveDateTime>,
    end: Option<NaiveDateTime>,
    site_id: Option<i64>,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowseLogQuery {
    start: NaiveDateTime,
    end: NaiveDateTime,
    #[serde(default)]
    site_id: i64,
    timezone: String,
}

#[derive(Debug, Deserialize)]
struct DomainQuery {
    domain: String,
}

#[derive(Debug, Deserialize)]
struct SitesCountQuery {
    #[serde(rename = "categoryId")]
    category_id: i64,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/webdata/browse-time", post(add_url_browse_time))
        .route("/api/webdata/sites", get(get_web_sites))
        .route("/api/webdata/sites-count", get(get_web_sites_count))
        .route("/api/webdata/sites/:id", get(get_web_site).put(update_web_site))
        .route("/api/webdata/site-by-domain", get(get_web_site_by_domain))
        .route(
            "/api/webdata/categories",
            get(get_web_site_categories).post(create_web_site_category),
        )
        .route(
            "/api/webdata/categories/:id",
            axum::routing::put(update_web_site_category).delete(delete_web_site_category),
        )
        .route(
            "/api/webdata/update-sites-category",
            post(update_web_sites_category),
        )
        .route(
            "/api/webdata/unset-category-sites",
            get(get_unset_category_web_sites),
        )
        .route("/api/webdata/clear", delete(clear_web_data))
        .route("/api/webdata/range", get(get_date_range_web_site_list))
        .route(
            "/api/webdata/categories-statistics",
            get(get_categories_statistics),
        )
        .route(
            "/api/webdata/browse-statistics",
            get(get_browse_data_statistics),
        )
        .route(
            "/api/webdata/browse-category-statistics",
            get(get_browse_data_by_category_statistics),
        )
        .route(
            "/api/webdata/browse-duration-total",
            get(get_browse_duration_total),
        )
        .route(
            "/api/webdata/browse-sites-total",
            get(get_browse_sites_total),
        )
        .route(
            "/api/webdata/browse-pages-total",
            get(get_browse_pages_total),
        )
        .route("/api/webdata/browse-log-list", get(get_browse_log_list))
        .route("/api/webdata/site-log-list", get(get_web_site_log_list))
        .route("/api/webdata/export", get(get_web_export_data))
        .route("/api/webdata/apply-url-match", post(apply_url_match))
}

async fn add_url_browse_time(
    State(state): State<Arc<AppState>>,
    Json(req): Json<AddUrlBrowseTimeRequest>,
) -> ApiResult<()> {
    state.writer.add_url_browse_time(req, None).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn get_web_sites(
    State(state): State<Arc<AppState>>,
    Query(q): Query<CategoryQuery>,
) -> ApiResult<Vec<WebSiteModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_web_sites(&state.pool, q.category_id, &state.config_service).await?,
    )))
}

async fn get_web_sites_count(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SitesCountQuery>,
) -> ApiResult<i64> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_web_sites_count(&state.pool, q.category_id).await?,
    )))
}

async fn get_web_site(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> ApiResult<Option<WebSiteModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_web_site(&state.pool, id).await?,
    )))
}

async fn get_web_site_by_domain(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DomainQuery>,
) -> ApiResult<Option<WebSiteModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_web_site_by_domain(&state.pool, &q.domain).await?,
    )))
}

async fn update_web_site(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Json(req): Json<WebSiteModel>,
) -> ApiResult<Option<WebSiteModel>> {
    Ok(Json(ApiResponse::ok(
        state.writer.update_web_site(id, req).await?,
    )))
}

async fn get_web_site_categories(
    State(state): State<Arc<AppState>>,
) -> ApiResult<Arc<Vec<WebSiteCategoryModel>>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_web_site_categories(&state.pool).await?,
    )))
}

async fn create_web_site_category(
    State(state): State<Arc<AppState>>,
    Json(req): Json<WebSiteCategoryModel>,
) -> ApiResult<WebSiteCategoryModel> {
    Ok(Json(ApiResponse::ok(
        state.writer.create_web_site_category(req).await?,
    )))
}

async fn update_web_site_category(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Json(req): Json<WebSiteCategoryModel>,
) -> ApiResult<()> {
    state.writer.update_web_site_category(id, req).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn delete_web_site_category(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
) -> ApiResult<()> {
    state.writer.delete_web_site_category(id).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn update_web_sites_category(
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateSitesCategoryRequest>,
) -> ApiResult<()> {
    state.writer.update_web_sites_category(req).await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn get_unset_category_web_sites(
    State(state): State<Arc<AppState>>,
) -> ApiResult<Vec<WebSiteModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_unset_category_web_sites(&state.pool, &state.config_service).await?,
    )))
}

async fn clear_web_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ClearWebQuery>,
) -> ApiResult<()> {
    state
        .writer
        .clear_web_data(
            q.start.map(|d| d.date()),
            q.end.map(|d| d.date()),
            q.site_id,
            q.timezone,
        )
        .await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn get_date_range_web_site_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SiteDateRangeQuery>,
) -> ApiResult<Vec<WebSiteModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_date_range_web_site_list(
            &state.pool,
            q.start,
            q.end,
            q.take,
            q.skip,
            q.is_time,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_categories_statistics(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateRangeQuery>,
) -> ApiResult<Vec<InfrastructureDataModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_categories_statistics(
            &state.pool,
            q.start.date(),
            q.end.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_browse_data_statistics(
    State(state): State<Arc<AppState>>,
    Query(q): Query<BrowseLogQuery>,
) -> ApiResult<Vec<InfrastructureDataModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_browse_data_statistics(
            &state.pool,
            q.start,
            q.end,
            q.site_id,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_browse_data_by_category_statistics(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateRangeQuery>,
) -> ApiResult<Vec<ColumnDataModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_browse_data_by_category_statistics(
            &state.pool,
            q.start.date(),
            q.end.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_browse_duration_total(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateRangeQuery>,
) -> ApiResult<i64> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_browse_duration_total(
            &state.pool,
            q.start,
            q.end,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_browse_sites_total(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateRangeQuery>,
) -> ApiResult<i64> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_browse_sites_total(
            &state.pool,
            q.start,
            q.end,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_browse_pages_total(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateRangeQuery>,
) -> ApiResult<i64> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_browse_pages_total(
            &state.pool,
            q.start,
            q.end,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_browse_log_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<BrowseLogQuery>,
) -> ApiResult<Vec<WebBrowseLogModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_browse_log_list(
            &state.pool,
            q.start,
            q.end,
            q.site_id,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_web_site_log_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateRangeQuery>,
) -> ApiResult<Vec<WebSiteModel>> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_web_site_log_list(
            &state.pool,
            q.start,
            q.end,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_web_export_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateRangeQuery>,
) -> ApiResult<crate::models::web::WebExportDataResult> {
    Ok(Json(ApiResponse::ok(
        WebDataService::get_web_export_data(
            &state.pool,
            q.start,
            q.end,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn apply_url_match(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ApplyMatchRequest>,
) -> ApiResult<usize> {
    Ok(Json(ApiResponse::ok(
        state.writer.apply_url_match(req.patterns).await?,
    )))
}
