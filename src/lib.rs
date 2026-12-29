use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const PLUGIN_ID: &str = "ai_deepseek";
pub const PROVIDER_KEY: &str = "deepseek";
pub const DISPLAY_NAME: &str = "DeepSeek";
pub const DEFAULT_EXECUTABLE: &str = "dsh";
pub const SERVICE_NAME: &str = "ai.provider.deepseek";
pub const MODULE_SERVICE_NAME: &str = "agent.module_provider.ai_deepseek";

const METADATA_JSON: &str = "{\"provider\": \"deepseek\", \"display_name\": \"DeepSeek\", \"default_executable\": \"dsh\", \"default_runner\": \"direct\", \"supports_native_session\": true, \"supports_model_override\": true, \"supports_dynamic_mcp\": true, \"supported_presets\": {\"execution_mode\": [\"read_only\", \"workspace_edit\", \"auto\"], \"reasoning_effort\": []}, \"suggested_models\": [\"deepseek-chat\", \"deepseek-reasoner\"], \"credential_fields\": [{\"key\": \"DEEPSEEK_API_KEY\", \"label\": \"DeepSeek API Key\", \"type\": \"secret\"}, {\"key\": \"DEEPSEEK_BASE_URL\", \"label\": \"DeepSeek Base URL\", \"type\": \"url\"}], \"auth\": {\"modes\": [\"api_key\"], \"default_mode\": \"api_key\"}, \"option_fields\": [{\"key\": \"permission_mode\", \"type\": \"select\", \"options\": [\"default\", \"read-only\", \"workspace-write\", \"danger-full-access\"]}, {\"key\": \"approval_policy\", \"type\": \"select\", \"options\": [\"default\", \"ask\", \"never\"]}]}";
const MODULE_SPEC_JSON: &str = "{\"id\": \"ai.deepseek\", \"name\": \"DeepSeek CLI\", \"kind\": \"tool\", \"source_type\": \"npm\", \"package\": \"@deepseek-ai/dsh\", \"requires\": [\"runtime.node\"], \"bins\": {\"dsh\": \"node_modules/.bin/dsh\"}, \"check\": [\"dsh\", \"--version\"]}";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandBuildRequest {
    pub executable: Option<String>,
    pub model: Option<String>,
    pub session_id: Option<String>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub execution_mode: String,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub mcp_config_path: Option<String>,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BuiltCommand {
    pub program: String,
    pub args: Vec<String>,
    pub stdin_payload: String,
    pub extra_env: BTreeMap<String, String>,
}

pub fn provider_metadata() -> Value {
    serde_json::from_str(METADATA_JSON).unwrap()
}

pub fn module_catalog_spec() -> Value {
    serde_json::from_str(MODULE_SPEC_JSON).unwrap()
}

pub fn validate_session_id(session_id: &str) -> Result<(), String> {
    let trimmed = session_id.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > 128 {
        return Err("会话标识格式非法".to_string());
    }
    if !trimmed
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '-' || character == '.')
    {
        return Err("会话标识包含非法字符".to_string());
    }
    Ok(())
}

pub fn validate_cli_version(version: &str) -> Result<(), String> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > 64 {
        return Err("CLI 版本号长度超过 64 字符限制".to_string());
    }
    let first = trimmed.chars().next().unwrap();
    if !first.is_ascii_alphanumeric() {
        return Err("CLI 版本号必须以字母或数字开头".to_string());
    }
    if !trimmed.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '+' | '-')
    }) {
        return Err("CLI 版本号包含非法字符".to_string());
    }
    Ok(())
}

pub fn build_version_command(executable: Option<&str>) -> Vec<String> {
    let program = executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_EXECUTABLE);
    vec![program.to_string(), "--version".to_string()]
}

pub fn build_command(request: &CommandBuildRequest) -> Result<BuiltCommand, String> {
    let program = request
        .executable
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_EXECUTABLE)
        .to_string();

    let mut args: Vec<String> = ["--profile", "headless", "--json"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mut extra_env = BTreeMap::new();

    let model_flag = "";
    if !model_flag.is_empty() {
        if let Some(model) = request
            .model
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            args.push(model_flag.to_string());
            args.push(model.to_string());
        }
    }

    let effort_flag = "";
    if !effort_flag.is_empty() {
        if let Some(effort) = request
            .reasoning_effort
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty() && *value != "default")
        {
            args.push(effort_flag.to_string());
            args.push(effort.to_string());
        }
    }

    let mode_args: &[&str] = match request.execution_mode.as_str() {
        "auto" => &["--permission-mode", "danger-full-access", "--approval-policy", "never"],
        "workspace_edit" => &["--permission-mode", "workspace-write"],
        "read_only" => &["--permission-mode", "read-only"],
        _ => &[],
    };
    for flag in mode_args {
        args.push((*flag).to_string());
    }

    if true {
        if let Some(mcp_path) = request
            .mcp_config_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            match PROVIDER_KEY {
                "claude" => {
                    args.push("--mcp-config".to_string());
                    args.push(mcp_path.to_string());
                    args.push("--strict-mcp-config".to_string());
                }
                "codebuddy" => {
                    args.push("--mcp-config".to_string());
                    args.push(mcp_path.to_string());
                }
                "gemini" => {
                    extra_env.insert("GEMINI_CLI_SYSTEM_SETTINGS_PATH".to_string(), mcp_path.to_string());
                    extra_env.insert("GEMINI_CLI_TRUST_WORKSPACE".to_string(), "true".to_string());
                }
                "deepseek" => {
                    args.push("--patch".to_string());
                    args.push(mcp_path.to_string());
                }
                "antigravity" => {
                    args.push("--settings".to_string());
                    args.push(mcp_path.to_string());
                }
                _ => {}
            }
        }
    }

    for extra in &request.extra_args {
        args.push(extra.clone());
    }

    let session_flag = "--session-id";
    if let Some(session_id) = request
        .session_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        validate_session_id(session_id)?;
        args.push(session_flag.to_string());
        args.push(session_id.to_string());
    }

    if PROVIDER_KEY == "codex" || PROVIDER_KEY == "deepseek" {
        args.push("-".to_string());
    }

    let stdin_payload = if "plain" == "agy_json" {
        format!(
            "{}\n",
            json!({
                "event": "user",
                "message": { "content": request.prompt }
            })
        )
    } else {
        request.prompt.clone()
    };

    Ok(BuiltCommand {
        program,
        args,
        stdin_payload,
        extra_env,
    })
}

pub fn parse_stream_event(line: &str) -> Option<Value> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let raw: Value = serde_json::from_str(trimmed).ok()?;
    let event_type = raw
        .get("type")
        .or_else(|| raw.get("event"))
        .and_then(Value::as_str)
        .unwrap_or("raw");
    let session_id = raw
        .get("session_id")
        .or_else(|| raw.get("thread_id"))
        .or_else(|| raw.get("conversation_id"))
        .and_then(Value::as_str);
    let delta = raw
        .get("delta")
        .or_else(|| raw.get("text"))
        .or_else(|| raw.pointer("/message/content"))
        .and_then(Value::as_str);
    Some(json!({
        "provider": PROVIDER_KEY,
        "event_type": event_type,
        "session_id": session_id,
        "text": delta,
        "raw": raw
    }))
}

pub fn dispatch_json(method: &str, payload: &Value) -> Result<Value, String> {
    match method {
        "get_metadata" => Ok(provider_metadata()),
        "get_module_catalog" => Ok(module_catalog_spec()),
        "build_version_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_version_command(executable) }))
        }
        "build_command" => {
            let request: CommandBuildRequest = serde_json::from_value(payload.clone())
                .map_err(|error| format!("解析命令构建请求失败：{error}"))?;
            let command = build_command(&request)?;
            serde_json::to_value(command).map_err(|error| format!("序列化命令失败：{error}"))
        }
        "parse_stdout_line" => {
            let line = payload.get("line").and_then(Value::as_str).unwrap_or("");
            Ok(json!({ "event": parse_stream_event(line) }))
        }
        "validate_global_config" => {
            let version = payload
                .get("cli_version")
                .and_then(Value::as_str)
                .unwrap_or("");
            validate_cli_version(version)?;
            Ok(json!({ "valid": true, "cli_version": version.trim() }))
        }
        other => Err(format!("不支持的 AI Provider Wasm 方法：{other}")),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_alloc(length: i32) -> i32 {
    let size = length.max(0) as usize;
    let mut buffer = Vec::<u8>::with_capacity(size);
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer as usize as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_dealloc(pointer: i32, length: i32) {
    let size = length.max(0) as usize;
    if pointer == 0 || size == 0 {
        return;
    }
    unsafe {
        let _ = Vec::from_raw_parts(pointer as usize as *mut u8, 0, size);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tn_invoke(pointer: i32, length: i32) -> i64 {
    let input_bytes = if pointer == 0 || length <= 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(pointer as usize as *const u8, length as usize) }
    };
    let envelope: Value = match serde_json::from_slice(input_bytes) {
        Ok(value) => value,
        Err(error) => {
            return write_wasm_response(&json!({
                "ok": false,
                "error": format!("解析调用参数失败：{error}")
            }));
        }
    };
    let method = envelope
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let payload = envelope.get("payload").cloned().unwrap_or(Value::Null);
    let response = match dispatch_json(method, &payload) {
        Ok(data) => json!({ "ok": true, "data": data }),
        Err(error) => json!({ "ok": false, "error": error }),
    };
    write_wasm_response(&response)
}

fn write_wasm_response(value: &Value) -> i64 {
    let mut encoded = serde_json::to_vec(value).unwrap_or_default();
    let output_len = encoded.len() as u64;
    let output_ptr = encoded.as_mut_ptr() as usize as u64;
    std::mem::forget(encoded);
    ((output_ptr << 32) | (output_len & 0xFFFF_FFFF)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_command_validates_config_and_dispatches_wasm_methods() {
        let metadata = dispatch_json("get_metadata", &json!({})).unwrap();
        assert_eq!(metadata["provider"], json!(PROVIDER_KEY));
        assert_eq!(metadata["default_executable"], json!(DEFAULT_EXECUTABLE));

        let catalog = dispatch_json("get_module_catalog", &json!({})).unwrap();
        assert_eq!(catalog["id"], json!(format!("ai.{PROVIDER_KEY}")));

        let built = dispatch_json(
            "build_command",
            &json!({
                "model": "test-model",
                "session_id": "sess_001",
                "prompt": "分析日志",
                "execution_mode": "auto",
                "reasoning_effort": "high",
                "mcp_config_path": "/tmp/mcp.json"
            }),
        )
        .unwrap();
        assert_eq!(built["program"], json!(DEFAULT_EXECUTABLE));
        assert!(
            built["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item == "sess_001")
        );

        assert!(validate_session_id("-invalid").is_err());
        assert!(validate_cli_version("1.2.3-beta.1").is_ok());
        assert!(validate_cli_version("../bad").is_err());
        assert!(
            parse_stream_event(r#"{"type":"result","session_id":"s1","text":"done"}"#).is_some()
        );
    }
}
