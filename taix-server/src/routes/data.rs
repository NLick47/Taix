use axum::{
    extract::{Extension, Path, Query, State},
    routing::{delete, get},
    Json, Router,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::models::log::{
    AppSessionModel, ColumnDataModel, DailyLogModel, ExportDataResult, HoursLogModel, TodaySummary,
};
use crate::db_writer::WriteHandle;
use crate::plugins::{current, PluginState};
use crate::response::ApiResponse;
use crate::services::config::ConfigService;
use crate::services::data::{DataService, OngoingSession};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RangeQuery {
    start: NaiveDateTime,
    end: NaiveDateTime,
    #[serde(default = "default_neg")]
    take: i64,
    #[serde(default = "default_neg")]
    skip: i64,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProcessMonthQuery {
    app_id: i64,
    month: NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClearQuery {
    month: Option<NaiveDateTime>,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClearRangeQuery {
    start: NaiveDateTime,
    end: NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TimeRangeQuery {
    time: NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HoursRangeQuery {
    start: NaiveDateTime,
    end: NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DateQuery {
    date: NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct YearQuery {
    year: NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(non_snake_case)]
struct AppDateQuery {
    appId: i64,
    date: NaiveDateTime,
    timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(non_snake_case)]
struct AppRangeQuery {
    appId: i64,
    start: NaiveDateTime,
    end: NaiveDateTime,
    timezone: String,
}

fn default_neg() -> i64 { -1 }

pub fn router() -> Router<SqlitePool> {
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

async fn get_date_range_log_list(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<RangeQuery>) -> Json<ApiResponse<Vec<DailyLogModel>>> {
    match DataService::get_date_range_log_list(&pool, q.start.date(), q.end.date(), q.take, q.skip, &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_process_month_log_list(State(pool): State<SqlitePool>, Query(q): Query<ProcessMonthQuery>) -> Json<ApiResponse<Vec<DailyLogModel>>> {
    match DataService::get_process_month_log_list(&pool, q.app_id, q.month.date(), &q.timezone).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn clear_app_data(Extension(writer): Extension<WriteHandle>, Path(app_id): Path<i64>, Query(q): Query<ClearQuery>) -> Json<ApiResponse<()>> {
    match writer.clear_app_data(app_id, q.month.map(|d| d.date()), q.timezone).await {
        Ok(_) => Json(ApiResponse::ok_empty()),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn clear_range(Extension(writer): Extension<WriteHandle>, Query(q): Query<ClearRangeQuery>) -> Json<ApiResponse<()>> {
    match writer.clear_range(q.start.date(), q.end.date(), q.timezone).await {
        Ok(_) => Json(ApiResponse::ok_empty()),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_time_range_log_list(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<TimeRangeQuery>) -> Json<ApiResponse<Vec<HoursLogModel>>> {
    match DataService::get_time_range_log_list(&pool, q.time, &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_hours_range_log_list(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<HoursRangeQuery>) -> Json<ApiResponse<Vec<HoursLogModel>>> {
    match DataService::get_hours_range_log_list(&pool, q.start, q.end, &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_range_total_data(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<RangeQuery>) -> Json<ApiResponse<Vec<f64>>> {
    match DataService::get_range_total_data(&pool, q.start.date(), q.end.date(), &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_month_total_data(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<YearQuery>) -> Json<ApiResponse<Vec<f64>>> {
    match DataService::get_month_total_data(&pool, q.year.date(), &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_category_hours_data(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<DateQuery>) -> Json<ApiResponse<Vec<ColumnDataModel>>> {
    match DataService::get_category_hours_data(&pool, q.date.date(), &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_category_range_data(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<RangeQuery>) -> Json<ApiResponse<Vec<ColumnDataModel>>> {
    match DataService::get_category_range_data(&pool, q.start.date(), q.end.date(), &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_category_year_data(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<DateQuery>) -> Json<ApiResponse<Vec<ColumnDataModel>>> {
    match DataService::get_category_year_data(&pool, q.date.date(), &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

/// 插件与界面共用；tz 缺省 = 宿主机时区
async fn get_today_summary(
    State(pool): State<SqlitePool>,
    Extension(plugins): Extension<Arc<PluginState>>,
    Query(q): Query<TodaySummaryQuery>,
) -> Json<ApiResponse<TodaySummary>> {
    let tz = q
        .tz
        .unwrap_or_else(|| crate::utils::host_timezone().name().to_string());
    let ongoing = if q.include_ongoing {
        current::ongoing_session(&plugins, &pool)
            .await
            .map(|(process, since_epoch)| OngoingSession {
                process,
                since_epoch,
            })
    } else {
        None
    };
    match DataService::today_summary(&pool, &tz, ongoing.as_ref()).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse {
            code: 500,
            message: e.to_string(),
            data: None,
        }),
    }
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

async fn get_app_day_data(State(pool): State<SqlitePool>, Query(q): Query<AppDateQuery>) -> Json<ApiResponse<Vec<ColumnDataModel>>> {
    match DataService::get_app_day_data(&pool, q.appId, q.date.date(), &q.timezone).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_app_range_data(State(pool): State<SqlitePool>, Query(q): Query<AppRangeQuery>) -> Json<ApiResponse<Vec<ColumnDataModel>>> {
    match DataService::get_app_range_data(&pool, q.appId, q.start.date(), q.end.date(), &q.timezone).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_app_year_data(State(pool): State<SqlitePool>, Query(q): Query<AppDateQuery>) -> Json<ApiResponse<Vec<ColumnDataModel>>> {
    match DataService::get_app_year_data(&pool, q.appId, q.date.date(), &q.timezone).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_date_range_app_count(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<RangeQuery>) -> Json<ApiResponse<i64>> {
    match DataService::get_date_range_app_count(&pool, q.start.date(), q.end.date(), &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_app_sessions(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<HoursRangeQuery>) -> Json<ApiResponse<Vec<AppSessionModel>>> {
    match DataService::get_app_sessions(&pool, q.start, q.end, &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}

async fn get_export_data(State(pool): State<SqlitePool>, Extension(config_service): Extension<Arc<ConfigService>>, Query(q): Query<RangeQuery>) -> Json<ApiResponse<ExportDataResult>> {
    match DataService::get_export_data(&pool, q.start.date(), q.end.date(), &q.timezone, &config_service).await {
        Ok(data) => Json(ApiResponse::ok(data)),
        Err(e) => Json(ApiResponse { code: 500, message: e.to_string(), data: None }),
    }
}
