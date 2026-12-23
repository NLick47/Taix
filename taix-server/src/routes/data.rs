use axum::{
    extract::{Path, Query, State},
    routing::{delete, get},
    Json, Router,
};
use serde::Deserialize;
use std::sync::Arc;

use crate::models::log::{
    AppSessionModel, ColumnDataModel, DailyLogModel, ExportDataResult, HoursLogModel, TodaySummary,
};
use crate::models::query::{
    AppDateQuery, AppRangeQuery, DateQuery, HoursRangeQuery, RangeQuery, TimeRangeQuery, YearQuery,
};
use crate::plugins::current;
use crate::response::{ApiResult, ApiResponse};
use crate::services::data::{DataService, OngoingSession};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProcessMonthQuery {
    app_id: i64,
    month: chrono::NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClearQuery {
    month: Option<chrono::NaiveDateTime>,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClearRangeQuery {
    start: chrono::NaiveDateTime,
    end: chrono::NaiveDateTime,
    timezone: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/data/sessions", get(get_app_sessions))
        .route("/api/data/today-summary", get(get_today_summary))
        .route("/api/data/range", get(get_date_range_log_list))
        .route("/api/data/process-month", get(get_process_month_log_list))
        .route("/api/data/clear/:app_id", delete(clear_app_data))
        .route("/api/data/clear-range", delete(clear_range))
        .route("/api/data/time-range", get(get_time_range_log_list))
        .route("/api/data/hours-range", get(get_hours_range_log_list))
        .route("/api/data/range-total", get(get_range_total_data))
        .route("/api/data/month-total", get(get_month_total_data))
        .route("/api/data/category-hours", get(get_category_hours_data))
        .route("/api/data/category-range", get(get_category_range_data))
        .route("/api/data/category-year", get(get_category_year_data))
        .route("/api/data/app-day", get(get_app_day_data))
        .route("/api/data/app-range", get(get_app_range_data))
        .route("/api/data/app-year", get(get_app_year_data))
        .route("/api/data/range-app-count", get(get_date_range_app_count))
        .route("/api/data/export", get(get_export_data))
}

async fn get_date_range_log_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<RangeQuery>,
) -> ApiResult<Vec<DailyLogModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_date_range_log_list(
            &state.pool,
            q.start.date(),
            q.end.date(),
            q.take,
            q.skip,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_process_month_log_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ProcessMonthQuery>,
) -> ApiResult<Vec<DailyLogModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_process_month_log_list(
            &state.pool,
            q.app_id,
            q.month.date(),
            &q.timezone,
        )
        .await?,
    )))
}

async fn clear_app_data(
    State(state): State<Arc<AppState>>,
    Path(app_id): Path<i64>,
    Query(q): Query<ClearQuery>,
) -> ApiResult<()> {
    state
        .writer
        .clear_app_data(app_id, q.month.map(|d| d.date()), q.timezone)
        .await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn clear_range(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ClearRangeQuery>,
) -> ApiResult<()> {
    state
        .writer
        .clear_range(q.start.date(), q.end.date(), q.timezone)
        .await?;
    Ok(Json(ApiResponse::ok_empty()))
}

async fn get_time_range_log_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<TimeRangeQuery>,
) -> ApiResult<Vec<HoursLogModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_time_range_log_list(
            &state.pool,
            q.time,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_hours_range_log_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HoursRangeQuery>,
) -> ApiResult<Vec<HoursLogModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_hours_range_log_list(
            &state.pool,
            q.start,
            q.end,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_range_total_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<RangeQuery>,
) -> ApiResult<Vec<f64>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_range_total_data(
            &state.pool,
            q.start.date(),
            q.end.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_month_total_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<YearQuery>,
) -> ApiResult<Vec<f64>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_month_total_data(
            &state.pool,
            q.year.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_category_hours_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateQuery>,
) -> ApiResult<Vec<ColumnDataModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_category_hours_data(
            &state.pool,
            q.date.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_category_range_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<RangeQuery>,
) -> ApiResult<Vec<ColumnDataModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_category_range_data(
            &state.pool,
            q.start.date(),
            q.end.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_category_year_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DateQuery>,
) -> ApiResult<Vec<ColumnDataModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_category_year_data(
            &state.pool,
            q.date.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

/// 插件与界面共用；tz 缺省 = 宿主机时区
async fn get_today_summary(
    State(state): State<Arc<AppState>>,
    Query(q): Query<TodaySummaryQuery>,
) -> ApiResult<TodaySummary> {
    let tz = q
        .tz
        .unwrap_or_else(|| crate::utils::host_timezone().name().to_string());
    let ongoing = if q.include_ongoing {
        current::ongoing_session(&state.plugin_state, &state.pool)
            .await
            .map(|(process, since_epoch)| OngoingSession {
                process,
                since_epoch,
            })
    } else {
        None
    };
    Ok(Json(ApiResponse::ok(
        DataService::today_summary(&state.pool, &tz, ongoing.as_ref()).await?,
    )))
}

#[derive(Debug, Deserialize)]
struct TodaySummaryQuery {
    #[serde(default)]
    tz: Option<String>,
    #[serde(
        default,
        rename = "includeOngoing",
        deserialize_with = "crate::models::request::deserialize_bool_insensitive"
    )]
    include_ongoing: bool,
}

async fn get_app_day_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AppDateQuery>,
) -> ApiResult<Vec<ColumnDataModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_app_day_data(&state.pool, q.app_id, q.date.date(), &q.timezone).await?,
    )))
}

async fn get_app_range_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AppRangeQuery>,
) -> ApiResult<Vec<ColumnDataModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_app_range_data(
            &state.pool,
            q.app_id,
            q.start.date(),
            q.end.date(),
            &q.timezone,
        )
        .await?,
    )))
}

async fn get_app_year_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AppDateQuery>,
) -> ApiResult<Vec<ColumnDataModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_app_year_data(&state.pool, q.app_id, q.date.date(), &q.timezone).await?,
    )))
}

async fn get_date_range_app_count(
    State(state): State<Arc<AppState>>,
    Query(q): Query<RangeQuery>,
) -> ApiResult<i64> {
    Ok(Json(ApiResponse::ok(
        DataService::get_date_range_app_count(
            &state.pool,
            q.start.date(),
            q.end.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_app_sessions(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HoursRangeQuery>,
) -> ApiResult<Vec<AppSessionModel>> {
    Ok(Json(ApiResponse::ok(
        DataService::get_app_sessions(
            &state.pool,
            q.start,
            q.end,
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}

async fn get_export_data(
    State(state): State<Arc<AppState>>,
    Query(q): Query<RangeQuery>,
) -> ApiResult<ExportDataResult> {
    Ok(Json(ApiResponse::ok(
        DataService::get_export_data(
            &state.pool,
            q.start.date(),
            q.end.date(),
            &q.timezone,
            &state.config_service,
        )
        .await?,
    )))
}
