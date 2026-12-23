use chrono::NaiveDateTime;
use serde::Deserialize;

pub fn default_neg() -> i64 {
    -1
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateRangeQuery {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RangeQuery {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    #[serde(default = "default_neg")]
    pub take: i64,
    #[serde(default = "default_neg")]
    pub skip: i64,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateQuery {
    pub date: NaiveDateTime,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YearQuery {
    pub year: NaiveDateTime,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeRangeQuery {
    pub time: NaiveDateTime,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoursRangeQuery {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDateQuery {
    pub app_id: i64,
    pub date: NaiveDateTime,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRangeQuery {
    pub app_id: i64,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub timezone: String,
}
