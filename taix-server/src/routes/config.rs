use axum::{
    extract::State,
    routing::get,
    Json, Router,
};
use serde_json::Value;
use std::sync::Arc;

use crate::models::config::ConfigModel;
use crate::response::{ApiError, ApiResult, ApiResponse};
use crate::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/api/config", get(get_config).post(save_config))
}

async fn get_config(State(state): State<Arc<AppState>>) -> ApiResult<Value> {
    let config = state.config_service.get_or_load().await?;
    let mut value = serde_json::to_value(config.as_ref())
        .map_err(|e| ApiError::internal(format!("Failed to serialize config: {}", e)))?;
    to_camel_case_keys(&mut value);
    Ok(Json(ApiResponse::ok(value)))
}

async fn save_config(
    State(state): State<Arc<AppState>>,
    Json(mut req): Json<Value>,
) -> ApiResult<()> {
    to_pascal_case_keys(&mut req);
    let config: ConfigModel = serde_json::from_value(req)
        .map_err(|e| ApiError::business(format!("Invalid config format: {}", e)))?;

    // 读取旧配置，用于比较 is_web_enabled 是否变化
    let old_enabled = match state.config_service.get_cached().await {
        Ok(old) => old.general.is_web_enabled,
        Err(_) => match state.config_service.get_or_load().await {
            Ok(old) => old.general.is_web_enabled,
            Err(e) => {
                tracing::warn!("Failed to load old config before save: {}", e);
                false
            }
        },
    };

    let new_enabled = config.general.is_web_enabled;
    state.config_service.save(&config).await?;

    if old_enabled != new_enabled {
        let _ = state.web_enabled_tx.send(new_enabled);
        tracing::info!(
            "WebSocket enabled config changed: {} -> {}",
            old_enabled,
            new_enabled
        );
    }
    Ok(Json(ApiResponse::ok_empty()))
}

fn to_camel_case_keys(value: &mut Value) {
    if let Value::Object(map) = value {
        let old_map = std::mem::take(map);
        for (k, mut v) in old_map {
            to_camel_case_keys(&mut v);
            map.insert(to_camel_case(&k), v);
        }
    } else if let Value::Array(arr) = value {
        for v in arr {
            to_camel_case_keys(v);
        }
    }
}

fn to_pascal_case_keys(value: &mut Value) {
    if let Value::Object(map) = value {
        let old_map = std::mem::take(map);
        for (k, mut v) in old_map {
            to_pascal_case_keys(&mut v);
            map.insert(to_pascal_case(&k), v);
        }
    } else if let Value::Array(arr) = value {
        for v in arr {
            to_pascal_case_keys(v);
        }
    }
}

fn to_camel_case(s: &str) -> String {
    if s.is_empty() {
        return s.to_string();
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap().to_lowercase().to_string();
    first + chars.as_str()
}

fn to_pascal_case(s: &str) -> String {
    if s.is_empty() {
        return s.to_string();
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap().to_uppercase().to_string();
    first + chars.as_str()
}
