use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const PLUGIN_ID: &str = "ai_deepseek";
pub const PROVIDER_KEY: &str = "deepseek";
pub const DISPLAY_NAME: &str = "DeepSeek";
pub const DEFAULT_EXECUTABLE: &str = "dsh";
pub const SERVICE_NAME: &str = "ai.provider.deepseek";
pub const MODULE_ID: &str = "ai.deepseek";
pub const MODULE_SERVICE_NAME: &str = "agent.module_provider.ai_deepseek";

const NPM_PACKAGE: &str = "@deepseek-ai/dsh";
const STDERR_TAIL_CHARS: usize = 2000;
const OPTION_DEFAULT: &str = "default";
const PERMISSION_MODE_CHOICES: [&str; 4] = [
    OPTION_DEFAULT,
    "read-only",
    "workspace-write",
    "danger-full-access",
];
const APPROVAL_POLICY_CHOICES: [&str; 3] = [OPTION_DEFAULT, "ask", "never"];
const MCP_HTTP_TRANSPORTS: [&str; 3] = ["http", "streamable-http", "streamable_http"];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ParseState {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub error_emitted: bool,
    #[serde(default)]
    pub text_emitted: bool,
    #[serde(default)]
    pub last_text: String,
    #[serde(default)]
    pub usage: BTreeMap<String, i64>,
    #[serde(default)]
    pub usage_emitted: bool,
}

pub fn provider_metadata() -> Value {
    json!({
        "provider": PROVIDER_KEY,
        "display_name": DISPLAY_NAME,
        "icon": "icon-[ri--deepseek-line]",
        "default_executable": DEFAULT_EXECUTABLE,
        "default_runner": "direct",
        "supports_native_session": true,
        "supports_model_override": true,
        "supports_dynamic_mcp": true,
        "supported_presets": {
            "execution_mode": ["read_only", "workspace_edit", "auto"]
        },
        "suggested_models": [],
        "credential_fields": [
            {
                "key": "DEEPSEEK_API_KEY",
                "label": "API Key",
                "type": "secret",
                "placeholder": "sk-...",
                "description": "留空则使用 Runner HOME 中的 CLI 配置。"
            },
            {
                "key": "DEEPSEEK_BASE_URL",
                "label": "API Base URL",
                "type": "url",
                "placeholder": "https://api.deepseek.com",
                "description": "自定义中转或私有部署地址；留空使用官方默认地址。"
            }
        ],
        "secret_env_keys": ["DEEPSEEK_API_KEY"],
        "option_fields": [
            {
                "key": "permission_mode",
                "label": "权限预设",
                "type": "select",
                "scope": "runtime",
                "choices": [
                    { "value": OPTION_DEFAULT, "label": "默认（profile 默认 workspace-write）" },
                    { "value": "read-only", "label": "只读" },
                    { "value": "workspace-write", "label": "可写工作目录" },
                    { "value": "danger-full-access", "label": "完全访问，不经确认（危险）" }
                ],
                "default": OPTION_DEFAULT,
                "dangerous_values": ["danger-full-access"],
                "description": "对应 --permission-mode，选「默认」时不传该参数。danger-full-access 关闭文件沙箱且不再请求确认，Agent 可以执行任意命令、修改任意文件，只应在隔离的 Runner 中使用。"
            },
            {
                "key": "approval_policy",
                "label": "确认策略",
                "type": "select",
                "scope": "runtime",
                "choices": [
                    { "value": OPTION_DEFAULT, "label": "默认（跟随权限预设）" },
                    { "value": "ask", "label": "ask：需要确认" },
                    { "value": "never", "label": "never：需要确认的调用直接拒绝" }
                ],
                "default": OPTION_DEFAULT,
                "dangerous_values": [],
                "description": "对应 --approval-policy，在权限预设之后生效。headless 没有交互确认通道，never 会直接拒绝需要人工确认的工具调用。"
            }
        ]
    })
}

pub fn module_catalog(cli_version: &str) -> Value {
    json!([
        {
            "id": MODULE_ID,
            "name": DISPLAY_NAME,
            "kind": "tool",
            "source_type": "npm",
            "package": NPM_PACKAGE,
            "default_version": cli_version.trim(),
            "requires": ["runtime.node"],
            "bins": { DEFAULT_EXECUTABLE: format!("node_modules/.bin/{DEFAULT_EXECUTABLE}") },
            "check": [DEFAULT_EXECUTABLE, "--version"]
        }
    ])
}

pub fn module_specs(agent: &Value, cli_version: &str) -> Result<Value, String> {
    let has_ai_feature = agent
        .get("features")
        .and_then(Value::as_array)
        .is_some_and(|features| features.iter().any(|item| item.as_str() == Some("ai")));
    if !has_ai_feature {
        return Ok(json!([]));
    }
    let trimmed = cli_version.trim();
    if trimmed.is_empty() {
        return Ok(json!([]));
    }
    validate_cli_version(trimmed)?;
    Ok(json!([
        {
            "id": MODULE_ID,
            "kind": "tool",
            "version": trimmed,
            "requires": ["runtime.node"],
            "bins": { DEFAULT_EXECUTABLE: format!("node_modules/.bin/{DEFAULT_EXECUTABLE}") },
            "entry": [],
            "check": [DEFAULT_EXECUTABLE, "--version"]
        }
    ]))
}

pub fn validate_cli_version(version: &str) -> Result<(), String> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() > 64 {
        return Err(format!("CLI 版本号格式无效：{trimmed}"));
    }
    let first = trimmed.chars().next().unwrap();
    if !first.is_ascii_alphanumeric()
        || !trimmed.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '+' | '-')
        })
    {
        return Err(format!("CLI 版本号格式无效：{trimmed}"));
    }
    Ok(())
}

pub fn resolve_presets(presets: &Value) -> Value {
    let mut resolved = Map::new();
    let execution_mode = presets
        .get("execution_mode")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let permission_mode = match execution_mode {
        "read_only" => Some("read-only"),
        "workspace_edit" => Some("workspace-write"),
        "auto" => Some("danger-full-access"),
        _ => None,
    };
    if let Some(mode) = permission_mode {
        resolved.insert(
            "permission_mode".to_string(),
            Value::String(mode.to_string()),
        );
    }
    Value::Object(resolved)
}

pub fn build_version_command(executable: Option<&str>) -> Vec<String> {
    let program = resolve_executable(executable);
    vec![program, "--version".to_string()]
}

pub fn build_list_models_http_request(env: &Value) -> Result<Value, String> {
    let api_key = env
        .get("DEEPSEEK_API_KEY")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if api_key.is_empty() {
        return Err("未配置 DEEPSEEK_API_KEY，无法从 DeepSeek 接口拉取模型列表。".to_string());
    }
    let mut base_url = env
        .get("DEEPSEEK_BASE_URL")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("https://api.deepseek.com")
        .trim_end_matches('/')
        .to_string();
    if let Some(stripped) = base_url.strip_suffix("/anthropic") {
        base_url = stripped.trim_end_matches('/').to_string();
    }
    let url = if base_url.ends_with("/v1") {
        format!("{base_url}/models")
    } else {
        format!("{base_url}/v1/models")
    };
    Ok(json!({
        "url": url,
        "headers": {
            "Accept": "application/json",
            "Authorization": format!("Bearer {api_key}"),
            "x-api-key": api_key
        },
        "timeout_seconds": 15
    }))
}

pub fn parse_models_http_response(body: &str) -> Vec<String> {
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let items = if let Some(object) = payload.as_object() {
        object.get("data").and_then(Value::as_array)
    } else {
        payload.as_array()
    };
    let Some(items) = items else {
        return Vec::new();
    };
    let mut models = Vec::new();
    for item in items {
        let model_id = if let Some(object) = item.as_object() {
            object
                .get("id")
                .map(|value| value_to_string_or_empty(Some(value)))
                .unwrap_or_default()
        } else if let Some(text) = item.as_str() {
            text.to_string()
        } else {
            String::new()
        };
        let trimmed = model_id.trim();
        if !trimmed.is_empty() && !models.iter().any(|existing| existing == trimmed) {
            models.push(trimmed.to_string());
        }
    }
    models
}

pub fn build_command(request: &Value) -> Result<Value, String> {
    let object = request
        .as_object()
        .ok_or_else(|| "命令构建请求必须是对象。".to_string())?;
    let prompt = value_to_string_or_empty(object.get("prompt"));
    let program = resolve_executable(object.get("executable").and_then(Value::as_str));
    let model = value_to_string_or_empty(object.get("model"))
        .trim()
        .to_string();
    let session_id = object
        .get("native_session_id")
        .or_else(|| object.get("session_id"))
        .map(|value| value_to_string_or_empty(Some(value)))
        .unwrap_or_default()
        .trim()
        .to_string();
    let extra_args = parse_string_list(object.get("extra_args"), "extra_args")?;

    let mut merged_options = Map::new();
    if let Some(execution_mode) = object.get("execution_mode").and_then(Value::as_str) {
        if let Value::Object(preset_options) =
            resolve_presets(&json!({ "execution_mode": execution_mode }))
        {
            for (key, value) in preset_options {
                merged_options.insert(key, value);
            }
        }
    }
    if let Some(raw_options) = object.get("options") {
        if !raw_options.is_null() {
            let options_object = raw_options
                .as_object()
                .ok_or_else(|| "options 必须是对象。".to_string())?;
            for (key, value) in options_object {
                merged_options.insert(key.clone(), value.clone());
            }
        }
    }
    let permission_mode = parse_select_option(
        &merged_options,
        "permission_mode",
        &PERMISSION_MODE_CHOICES,
        "权限预设",
    )?;
    let approval_policy = parse_select_option(
        &merged_options,
        "approval_policy",
        &APPROVAL_POLICY_CHOICES,
        "确认策略",
    )?;

    if !model.is_empty() && !is_valid_model_name(&model) {
        return Err(format!("不支持的 DeepSeek 模型名称：{model}"));
    }

    let mcp_servers = match object.get("mcp_servers") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        _ => return Err("mcp_servers 必须是列表。".to_string()),
    };
    let runtime_dir = value_to_string_or_empty(object.get("runtime_dir"))
        .trim()
        .trim_end_matches('/')
        .to_string();

    let mut temp_files = Vec::new();
    let mut args = vec!["--profile".to_string(), "headless".to_string()];

    if !model.is_empty() {
        if runtime_dir.is_empty() {
            return Err("指定 DeepSeek 模型时缺少 runtime_dir。".to_string());
        }
        let patch_relative_path = "dsh_model_patch.yaml";
        let encoded_model = serde_json::to_string(&model)
            .map_err(|error| format!("序列化 DeepSeek 模型名称失败：{error}"))?;
        let patch_content = format!(
            "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: {encoded_model}\n"
        );
        let full_patch_path = format!("{runtime_dir}/{patch_relative_path}");
        temp_files.push(json!({
            "rel_path": patch_relative_path,
            "path": full_patch_path,
            "content": patch_content,
            "mode": "0600",
            "scope": "runtime"
        }));
        args.push("--patch".to_string());
        args.push(full_patch_path);
    }

    if !mcp_servers.is_empty() {
        if runtime_dir.is_empty() {
            return Err("挂载 DeepSeek 动态 MCP 时缺少 runtime_dir。".to_string());
        }
        let mcp_relative_path = "dsh_mcp_patch.yaml";
        let mcp_content = build_mcp_patch_yaml(&mcp_servers)?;
        let full_mcp_path = format!("{runtime_dir}/{mcp_relative_path}");
        temp_files.push(json!({
            "rel_path": mcp_relative_path,
            "path": full_mcp_path,
            "content": mcp_content,
            "mode": "0600",
            "scope": "runtime"
        }));
        args.push("--patch".to_string());
        args.push(full_mcp_path);
    } else if let Some(mcp_config_path) = object
        .get("mcp_config_path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        args.push("--patch".to_string());
        args.push(mcp_config_path.to_string());
    }

    args.push("--json".to_string());
    if !session_id.is_empty() {
        args.push("--session-id".to_string());
        args.push(session_id);
    }
    if permission_mode != OPTION_DEFAULT {
        args.push("--permission-mode".to_string());
        args.push(permission_mode);
    }
    if approval_policy != OPTION_DEFAULT {
        args.push("--approval-policy".to_string());
        args.push(approval_policy);
    }
    args.extend(extra_args);
    args.push("-".to_string());

    let mut argv = Vec::with_capacity(args.len() + 1);
    argv.push(program.clone());
    argv.extend(args.iter().cloned());

    let env = parse_extra_env(object.get("extra_env"))?;

    Ok(json!({
        "program": program,
        "args": args,
        "argv": argv,
        "stdin": prompt,
        "env": env,
        "temp_files": temp_files
    }))
}

pub fn create_parse_state() -> ParseState {
    ParseState::default()
}

pub fn parse_stdout_line(line: &str, state: &mut ParseState) -> Vec<Value> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(trimmed) else {
        return Vec::new();
    };
    dispatch_stream_payload(&payload, state)
}

pub fn finalize(return_code: i32, stderr_text: &str, state: &mut ParseState) -> Vec<Value> {
    let mut events = flush_usage(state);
    if return_code == 0 || state.error_emitted {
        return events;
    }
    let tail = tail_text(stderr_text, STDERR_TAIL_CHARS);
    let message = if tail.is_empty() {
        format!("{DISPLAY_NAME} 进程异常退出（退出码 {return_code}）。")
    } else {
        tail
    };
    state.error_emitted = true;
    events.push(json!({ "type": "error", "message": message }));
    events
}

pub fn dispatch_json(method: &str, payload: &Value) -> Result<Value, String> {
    match method {
        "get_metadata" => Ok(provider_metadata()),
        "resolve_presets" => {
            let presets = payload.get("presets").unwrap_or(payload);
            Ok(resolve_presets(presets))
        }
        "build_version_command" => {
            let executable = payload.get("executable").and_then(Value::as_str);
            Ok(json!({ "argv": build_version_command(executable) }))
        }
        "build_command" => build_command(payload),
        "create_parse_state" => {
            serde_json::to_value(create_parse_state())
                .map_err(|error| format!("序列化解析状态失败：{error}"))
        }
        "parse_stdout_line" => {
            let line = payload.get("line").and_then(Value::as_str).unwrap_or("");
            let mut state = deserialize_parse_state(payload.get("state"));
            let events = parse_stdout_line(line, &mut state);
            Ok(json!({ "events": events, "state": state }))
        }
        "finalize" => {
            let return_code = payload
                .get("return_code")
                .or_else(|| payload.get("exit_code"))
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            let stderr_text = payload
                .get("stderr_text")
                .or_else(|| payload.get("stderr"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut state = deserialize_parse_state(payload.get("state"));
            let events = finalize(return_code, stderr_text, &mut state);
            Ok(json!({ "events": events, "state": state }))
        }
        "build_auth_login_command" => Err(format!("厂商 {DISPLAY_NAME} 暂不支持远程终端登录。")),
        "build_auth_status_command" | "build_auth_logout_command" => {
            Ok(json!({ "argv": Value::Null, "supported": false }))
        }
        "parse_auth_output" => Ok(json!({
            "auth_url": "",
            "user_code": "",
            "needs_input": false,
            "input_prompt": "",
            "hint": ""
        })),
        "parse_auth_status" => Ok(json!({
            "logged_in": false,
            "auth_method": "none",
            "account": "",
            "detail": "",
            "error": ""
        })),
        "build_models_command" | "build_list_models_command" => {
            Ok(json!({ "argv": Value::Null }))
        }
        "build_list_models_http_request" => {
            let env = payload.get("env").unwrap_or(payload);
            build_list_models_http_request(env)
        }
        "parse_models_http_response" | "parse_models_output" => {
            let body = payload
                .get("body")
                .or_else(|| payload.get("stdout"))
                .and_then(Value::as_str)
                .unwrap_or("");
            Ok(json!({ "models": parse_models_http_response(body) }))
        }
        "list_models" => {
            if let Some(body) = payload
                .get("body")
                .or_else(|| payload.get("stdout"))
                .and_then(Value::as_str)
            {
                return Ok(json!({ "models": parse_models_http_response(body) }));
            }
            let env = payload.get("env").unwrap_or(payload);
            let http_request = build_list_models_http_request(env)?;
            Ok(json!({ "models": [], "http_request": http_request }))
        }
        "get_module_catalog" => {
            let version = extract_cli_version(payload)?;
            Ok(module_catalog(&version))
        }
        "get_module_specs" => {
            let agent = payload.get("agent").unwrap_or(payload);
            let version = extract_cli_version(payload)?;
            module_specs(agent, &version)
        }
        "set_module_version" => {
            let module_id = payload
                .get("module_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if module_id != MODULE_ID {
                return Err(format!("不支持更新模块：{module_id}"));
            }
            let version = parse_cli_version_field(payload.get("version"))?;
            Ok(json!({
                "module_id": MODULE_ID,
                "version": version,
                "config": { "cli_version": version },
                "sync_feature": "ai"
            }))
        }
        "validate_global_config" => {
            let raw_version = payload
                .get("cli_version")
                .or_else(|| payload.pointer("/config/cli_version"));
            let version = parse_cli_version_field(raw_version)?;
            Ok(json!({
                "valid": true,
                "cli_version": version,
                "config": { "cli_version": version }
            }))
        }
        "config_after_save" => {
            let raw_version = payload
                .pointer("/config/cli_version")
                .or_else(|| payload.get("cli_version"));
            let version = parse_cli_version_field(raw_version)?;
            let trigger_sync_agent_ids = collect_online_ai_agent_ids(payload.get("agents"));
            Ok(json!({
                "ok": true,
                "cli_version": version,
                "sync_feature": "ai",
                "sync_online_only": true,
                "trigger_sync_agent_ids": trigger_sync_agent_ids
            }))
        }
        other => Err(format!("不支持的 AI Provider Wasm 方法：{other}")),
    }
}

fn dispatch_stream_payload(payload: &Map<String, Value>, state: &mut ParseState) -> Vec<Value> {
    let event_type = payload.get("type").and_then(Value::as_str).unwrap_or("");
    match event_type {
        "session" => emit_session_event(
            payload.get("sessionId").or_else(|| payload.get("session_id")),
            state,
        ),
        "text" => emit_text_event(payload.get("text"), state),
        "thinking" => match payload.get("text").and_then(Value::as_str) {
            Some(text) if !text.is_empty() => vec![json!({ "type": "thought", "text": text })],
            _ => Vec::new(),
        },
        "tool_call" => {
            let call_id = value_to_string_or_empty(payload.get("callId"));
            let tool_name = payload
                .get("tool")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .unwrap_or("tool");
            let input = payload
                .get("input")
                .filter(|value| !value.is_null())
                .cloned()
                .unwrap_or_else(|| json!({}));
            vec![json!({
                "type": "tool_call",
                "id": call_id,
                "name": tool_name,
                "input": input
            })]
        }
        "tool_result" => vec![build_tool_result_event(payload)],
        "status" => {
            if payload.get("phase").and_then(Value::as_str) == Some("step_end") {
                add_usage(payload.get("usage"), state);
            }
            Vec::new()
        }
        "final" => handle_final_event(payload, state),
        "error" => {
            let trimmed = payload
                .get("message")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let message = if trimmed.is_empty() {
                format!("{DISPLAY_NAME} 运行失败。")
            } else {
                trimmed.to_string()
            };
            state.error_emitted = true;
            vec![json!({ "type": "error", "message": message })]
        }
        _ => Vec::new(),
    }
}

fn emit_session_event(raw_session_id: Option<&Value>, state: &mut ParseState) -> Vec<Value> {
    let value = value_to_string_or_empty(raw_session_id).trim().to_string();
    if value.is_empty() || !state.session_id.is_empty() {
        return Vec::new();
    }
    state.session_id = value.clone();
    vec![json!({ "type": "session", "native_session_id": value })]
}

fn emit_text_event(raw_text: Option<&Value>, state: &mut ParseState) -> Vec<Value> {
    let Some(raw) = raw_text.and_then(Value::as_str) else {
        return Vec::new();
    };
    if raw.is_empty() {
        return Vec::new();
    }
    let output_text = if state.text_emitted {
        format!("\n\n{raw}")
    } else {
        raw.to_string()
    };
    state.text_emitted = true;
    state.last_text = raw.to_string();
    vec![json!({ "type": "delta", "text": output_text })]
}

fn build_tool_result_event(payload: &Map<String, Value>) -> Value {
    let mut output = match payload.get("result") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
    };
    let mut is_error = payload.get("status").and_then(Value::as_str) == Some("error");
    if let Some(error_object) = payload.get("error").and_then(Value::as_object) {
        is_error = true;
        let mut detail_parts = Vec::new();
        for key in ["code", "reason"] {
            if let Some(value) = error_object.get(key) {
                let text = value_to_string_or_empty(Some(value));
                if !text.is_empty() {
                    detail_parts.push(text);
                }
            }
        }
        let detail = if detail_parts.is_empty() {
            value_to_string_or_empty(error_object.get("name"))
        } else {
            detail_parts.join(": ")
        };
        if !detail.is_empty() && !output.contains(&detail) {
            if output.is_empty() {
                output = detail;
            } else {
                output = format!("{output}\n{detail}");
            }
        }
    }
    json!({
        "type": "tool_result",
        "id": value_to_string_or_empty(payload.get("callId")),
        "output": output,
        "is_error": is_error
    })
}

fn add_usage(raw_usage: Option<&Value>, state: &mut ParseState) {
    let Some(usage) = raw_usage.and_then(Value::as_object) else {
        return;
    };
    for key in [
        "inputTokens",
        "outputTokens",
        "cacheReadTokens",
        "cacheWriteTokens",
    ] {
        if let Some(value) = parse_int_or_none(usage.get(key)) {
            let entry = state.usage.entry(key.to_string()).or_insert(0);
            *entry += value;
        }
    }
}

fn flush_usage(state: &mut ParseState) -> Vec<Value> {
    if state.usage_emitted || state.usage.is_empty() {
        return Vec::new();
    }
    state.usage_emitted = true;
    let mut event = Map::new();
    event.insert("type".to_string(), json!("usage"));
    if state.usage.contains_key("inputTokens")
        || state.usage.contains_key("cacheReadTokens")
        || state.usage.contains_key("cacheWriteTokens")
    {
        let total_input = state.usage.get("inputTokens").copied().unwrap_or(0)
            + state.usage.get("cacheReadTokens").copied().unwrap_or(0)
            + state.usage.get("cacheWriteTokens").copied().unwrap_or(0);
        event.insert("input_tokens".to_string(), json!(total_input));
    }
    if let Some(output_tokens) = state.usage.get("outputTokens").copied() {
        event.insert("output_tokens".to_string(), json!(output_tokens));
    }
    if let Some(cache_read) = state.usage.get("cacheReadTokens").copied() {
        event.insert("cache_read_tokens".to_string(), json!(cache_read));
    }
    vec![Value::Object(event)]
}

fn handle_final_event(payload: &Map<String, Value>, state: &mut ParseState) -> Vec<Value> {
    let mut events = emit_session_event(
        payload.get("sessionId").or_else(|| payload.get("session_id")),
        state,
    );
    if let Some(text) = payload.get("text").and_then(Value::as_str) {
        if !text.is_empty() {
            if !state.last_text.is_empty()
                && text.starts_with(&state.last_text)
                && text.len() > state.last_text.len()
            {
                let missing_tail = &text[state.last_text.len()..];
                events.push(json!({ "type": "delta", "text": missing_tail }));
                state.last_text = text.to_string();
            }
            events.push(json!({ "type": "message", "text": text }));
        }
    }
    events.extend(flush_usage(state));
    if let Some(error_message) = extract_reason_error(payload.get("reason")) {
        if !state.error_emitted {
            state.error_emitted = true;
            events.push(json!({ "type": "error", "message": error_message }));
        }
    }
    events
}

fn extract_reason_error(reason: Option<&Value>) -> Option<String> {
    let object = reason?.as_object()?;
    let kind = object.get("kind").and_then(Value::as_str).unwrap_or("");
    match kind {
        "completed" => None,
        "error" => {
            let error = object.get("error").and_then(Value::as_object);
            let message = error
                .and_then(|map| map.get("message"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let code = error
                .and_then(|map| map.get("code"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !code.is_empty() && !message.is_empty() {
                Some(format!("{code}: {message}"))
            } else if !message.is_empty() {
                Some(message.to_string())
            } else if !code.is_empty() {
                Some(code.to_string())
            } else {
                Some(format!("{DISPLAY_NAME} 运行失败。"))
            }
        }
        "aborted" => Some(format!("{DISPLAY_NAME} 运行被中止。")),
        "max-tokens" => Some(format!("{DISPLAY_NAME} 输出达到 token 上限。")),
        "blocked" => Some(format!("{DISPLAY_NAME} 运行被拦截（blocked）。")),
        other => {
            let label = if other.is_empty() { "unknown" } else { other };
            Some(format!("{DISPLAY_NAME} 运行未完成（{label}）。"))
        }
    }
}

fn build_mcp_patch_yaml(mcp_servers: &[Value]) -> Result<String, String> {
    let mut lines = vec!["- insert:".to_string()];
    let mut seen_names = HashSet::new();
    for (index, server) in mcp_servers.iter().enumerate() {
        let server_object = server
            .as_object()
            .ok_or_else(|| "mcp_servers 元素必须是对象。".to_string())?;
        let server_name = value_to_string_or_empty(server_object.get("name"))
            .trim()
            .to_string();
        if !is_valid_mcp_server_name(&server_name) {
            return Err(format!("不支持的 DeepSeek MCP 服务名称：{server_name}"));
        }
        if !seen_names.insert(server_name.clone()) {
            return Err(format!("重复的 DeepSeek MCP 服务名称：{server_name}"));
        }
        let transport_raw = value_to_string_or_empty(server_object.get("transport"));
        let transport = if transport_raw.trim().is_empty() {
            "http".to_string()
        } else {
            transport_raw.trim().to_ascii_lowercase()
        };
        if !MCP_HTTP_TRANSPORTS.contains(&transport.as_str()) {
            return Err(format!("DeepSeek 暂不支持的 MCP 传输类型：{transport}"));
        }
        let url = value_to_string_or_empty(server_object.get("url"))
            .trim()
            .to_string();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(format!("无效的 DeepSeek MCP 服务地址：{url}"));
        }
        let headers_map = match server_object.get("headers") {
            None | Some(Value::Null) => None,
            Some(Value::Object(map)) => Some(map),
            _ => {
                return Err(format!(
                    "DeepSeek MCP 服务 {server_name} 的 headers 必须是对象。"
                ));
            }
        };
        let id_json = serde_json::to_string(&format!("tn-mcp-{index}")).unwrap();
        let name_json = serde_json::to_string(&server_name).unwrap();
        let url_json = serde_json::to_string(&url).unwrap();
        lines.push(format!("    - id: {id_json}"));
        lines.push("      name: \"@deepseek-ai/dsh-mcp-client\"".to_string());
        lines.push("      config:".to_string());
        lines.push("        transport: \"streamable-http\"".to_string());
        lines.push(format!("        serverName: {name_json}"));
        lines.push(format!("        url: {url_json}"));
        if let Some(headers) = headers_map {
            if !headers.is_empty() {
                lines.push("        headers:".to_string());
                for (header_key, header_value) in headers {
                    let trimmed_key = header_key.trim();
                    if trimmed_key.is_empty() {
                        continue;
                    }
                    let encoded_key = serde_json::to_string(trimmed_key).unwrap();
                    let encoded_value =
                        serde_json::to_string(&value_to_string_or_empty(Some(header_value)))
                            .unwrap();
                    lines.push(format!("          {encoded_key}: {encoded_value}"));
                }
            }
        }
    }
    Ok(format!("{}\n", lines.join("\n")))
}

fn is_valid_model_name(model: &str) -> bool {
    if model.is_empty() || model.len() > 128 {
        return false;
    }
    let mut characters = model.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | ':' | '/' | '-')
        })
}

fn is_valid_mcp_server_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

fn parse_select_option(
    options: &Map<String, Value>,
    key: &str,
    choices: &[&str],
    label: &str,
) -> Result<String, String> {
    let raw = match options.get(key) {
        None | Some(Value::Null) => OPTION_DEFAULT.to_string(),
        Some(Value::String(text)) if text.trim().is_empty() => OPTION_DEFAULT.to_string(),
        Some(Value::String(text)) => text.trim().to_string(),
        Some(other) => other.to_string(),
    };
    if !choices.contains(&raw.as_str()) {
        return Err(format!("不支持的 DeepSeek {label}：{raw}"));
    }
    Ok(raw)
}

fn resolve_executable(executable: Option<&str>) -> String {
    executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_EXECUTABLE)
        .to_string()
}

fn value_to_string_or_empty(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn parse_string_list(value: Option<&Value>, field_name: &str) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) if text.is_empty() => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items
            .iter()
            .map(|item| match item {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect()),
        _ => Err(format!("{field_name} 必须是字符串列表。")),
    }
}

fn parse_int_or_none(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float_value| float_value as i64)),
        _ => None,
    }
}

fn parse_extra_env(value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    let mut env = BTreeMap::new();
    let Some(raw) = value else {
        return Ok(env);
    };
    if raw.is_null() {
        return Ok(env);
    }
    let object = raw
        .as_object()
        .ok_or_else(|| "extra_env 必须是对象。".to_string())?;
    for (key, entry_value) in object {
        env.insert(key.clone(), value_to_string_or_empty(Some(entry_value)));
    }
    Ok(env)
}

fn deserialize_parse_state(raw_state: Option<&Value>) -> ParseState {
    raw_state
        .filter(|value| value.is_object())
        .and_then(|value| serde_json::from_value::<ParseState>(value.clone()).ok())
        .unwrap_or_default()
}

fn extract_cli_version(payload: &Value) -> Result<String, String> {
    let raw = payload
        .get("cli_version")
        .or_else(|| payload.pointer("/config/cli_version"))
        .or_else(|| payload.pointer("/global_config/cli_version"));
    parse_cli_version_field(raw)
}

fn parse_cli_version_field(raw: Option<&Value>) -> Result<String, String> {
    let version = match raw {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.trim().to_string(),
        _ => return Err("cli_version 必须是字符串。".to_string()),
    };
    validate_cli_version(&version)?;
    Ok(version)
}

fn collect_online_ai_agent_ids(raw_agents: Option<&Value>) -> Vec<Value> {
    let Some(agents) = raw_agents.and_then(Value::as_array) else {
        return Vec::new();
    };
    agents
        .iter()
        .filter(|agent| {
            let is_online = agent.get("status").and_then(Value::as_str) == Some("ONLINE");
            let has_ai = agent
                .get("features")
                .and_then(Value::as_array)
                .is_some_and(|features| features.iter().any(|item| item.as_str() == Some("ai")));
            is_online && has_ai
        })
        .filter_map(|agent| agent.get("id").cloned())
        .collect()
}

fn tail_text(text: &str, limit: usize) -> String {
    let stripped = text.trim();
    let total = stripped.chars().count();
    if total <= limit {
        return stripped.to_string();
    }
    stripped.chars().skip(total - limit).collect()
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

fn encode_wasm_response_bytes(value: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(value).unwrap_or_default();
    bytes.shrink_to_fit();
    bytes
}

fn write_wasm_response(value: &Value) -> i64 {
    let mut bytes = encode_wasm_response_bytes(value);
    let output_length = bytes.len() as u64;
    let output_pointer = bytes.as_mut_ptr() as usize as u64;
    std::mem::forget(bytes);
    ((output_pointer << 32) | (output_length & 0xFFFF_FFFF)) as i64
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const RECORDED_SESSION_ID: &str = "session-80410a18-1c36-4a6c-91af-e72162bad7c9";
    const DOC_SESSION_ID: &str = "session-0c1d2e3f-4a5b-4c6d-8e7f-001122334455";

    fn fixture_text(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("backend")
            .join("tasknexus_ai_deepseek")
            .join("fixtures")
            .join(name);
        std::fs::read_to_string(path).unwrap()
    }

    fn parse_fixture_lines(content: &str) -> (Vec<Value>, Value) {
        let mut state = dispatch_json("create_parse_state", &json!({})).unwrap();
        let mut events = Vec::new();
        for line in content.lines() {
            let response =
                dispatch_json("parse_stdout_line", &json!({ "line": line, "state": state }))
                    .unwrap();
            events.extend(response["events"].as_array().unwrap().iter().cloned());
            state = response["state"].clone();
        }
        (events, state)
    }

    fn events_of_type<'a>(events: &'a [Value], event_type: &str) -> Vec<&'a Value> {
        events
            .iter()
            .filter(|event| event.get("type").and_then(Value::as_str) == Some(event_type))
            .collect()
    }

    fn joined_text(events: &[Value], event_type: &str) -> String {
        events_of_type(events, event_type)
            .into_iter()
            .filter_map(|event| event.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn matches_python_metadata_with_empty_suggested_models() {
        let metadata = dispatch_json("get_metadata", &json!({})).unwrap();
        assert_eq!(metadata["provider"], json!("deepseek"));
        assert_eq!(metadata["icon"], json!("icon-[ri--deepseek-line]"));
        assert_eq!(metadata["default_executable"], json!("dsh"));
        assert_eq!(metadata["supports_model_override"], json!(true));
        assert_eq!(metadata["supports_dynamic_mcp"], json!(true));
        assert_eq!(metadata["suggested_models"], json!([]));
        assert_eq!(metadata["secret_env_keys"], json!(["DEEPSEEK_API_KEY"]));
        assert_eq!(
            metadata["option_fields"][0]["dangerous_values"],
            json!(["danger-full-access"])
        );

        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "read_only" })).unwrap(),
            json!({ "permission_mode": "read-only" })
        );
        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "workspace_edit" }))
                .unwrap(),
            json!({ "permission_mode": "workspace-write" })
        );
        assert_eq!(
            dispatch_json("resolve_presets", &json!({ "execution_mode": "auto" })).unwrap(),
            json!({ "permission_mode": "danger-full-access" })
        );
    }

    #[test]
    fn builds_command_with_model_and_mcp_patches_without_approval_policy_never_on_auto() {
        let auto_command = dispatch_json(
            "build_command",
            &json!({
                "prompt": "只回复 OK",
                "execution_mode": "auto"
            }),
        )
        .unwrap();
        assert_eq!(
            auto_command["argv"],
            json!([
                "dsh",
                "--profile",
                "headless",
                "--json",
                "--permission-mode",
                "danger-full-access",
                "-"
            ])
        );
        assert!(
            !auto_command["argv"]
                .as_array()
                .unwrap()
                .contains(&json!("--approval-policy"))
        );

        let patched = dispatch_json(
            "build_command",
            &json!({
                "prompt": "分析",
                "model": "deepseek-flash",
                "runtime_dir": "__TN_RUNTIME_DIR__",
                "native_session_id": RECORDED_SESSION_ID,
                "mcp_servers": [
                    {
                        "name": "tasknexus",
                        "transport": "http",
                        "url": "https://tn.example.com/mcp",
                        "headers": {
                            "Authorization": "Bearer tnpat_secret",
                            "X-TaskNexus-MCP-Tools": "autotest_perf_*"
                        }
                    }
                ]
            }),
        )
        .unwrap();
        assert_eq!(
            patched["argv"],
            json!([
                "dsh",
                "--profile",
                "headless",
                "--patch",
                "__TN_RUNTIME_DIR__/dsh_model_patch.yaml",
                "--patch",
                "__TN_RUNTIME_DIR__/dsh_mcp_patch.yaml",
                "--json",
                "--session-id",
                RECORDED_SESSION_ID,
                "-"
            ])
        );
        let temp_files = patched["temp_files"].as_array().unwrap();
        assert_eq!(temp_files.len(), 2);
        assert_eq!(temp_files[0]["rel_path"], json!("dsh_model_patch.yaml"));
        assert_eq!(
            temp_files[0]["path"],
            json!("__TN_RUNTIME_DIR__/dsh_model_patch.yaml")
        );
        assert!(
            temp_files[0]["content"]
                .as_str()
                .unwrap()
                .contains("model: \"deepseek-flash\"")
        );
        assert_eq!(temp_files[1]["rel_path"], json!("dsh_mcp_patch.yaml"));
        let mcp_yaml = temp_files[1]["content"].as_str().unwrap();
        assert!(mcp_yaml.contains("- insert:"));
        assert!(mcp_yaml.contains("name: \"@deepseek-ai/dsh-mcp-client\""));
        assert!(mcp_yaml.contains("transport: \"streamable-http\""));
        assert!(mcp_yaml.contains("serverName: \"tasknexus\""));
        assert!(mcp_yaml.contains("\"Authorization\": \"Bearer tnpat_secret\""));

        assert!(dispatch_json("build_command", &json!({ "model": "deepseek-v4" })).is_err());
        assert!(
            dispatch_json(
                "build_command",
                &json!({ "model": "--bad", "runtime_dir": "/tmp/run" })
            )
            .is_err()
        );
        assert!(
            dispatch_json(
                "build_command",
                &json!({
                    "runtime_dir": "/tmp/run",
                    "mcp_servers": [{ "name": "bad name!", "url": "http://x" }]
                })
            )
            .is_err()
        );
        assert!(
            dispatch_json(
                "build_command",
                &json!({
                    "runtime_dir": "/tmp/run",
                    "mcp_servers": [{ "name": "tasknexus", "transport": "stdio", "url": "http://x" }]
                })
            )
            .is_err()
        );
    }

    #[test]
    fn parses_fixtures_extracts_camel_and_snake_session_id_and_recovers_8kb_truncation() {
        let (no_key_events, no_key_state) =
            parse_fixture_lines(&fixture_text("first_turn_no_key.jsonl"));
        assert_eq!(
            no_key_events[0],
            json!({ "type": "session", "native_session_id": RECORDED_SESSION_ID })
        );
        assert_eq!(no_key_state["session_id"], json!(RECORDED_SESSION_ID));
        assert_eq!(events_of_type(&no_key_events, "error").len(), 1);
        let finalized_no_key = dispatch_json(
            "finalize",
            &json!({
                "return_code": 1,
                "stderr_text": fixture_text("first_turn_no_key.stderr.txt"),
                "state": no_key_state
            }),
        )
        .unwrap();
        assert_eq!(finalized_no_key["events"], json!([]));

        let (unknown_events, _) = parse_fixture_lines(&fixture_text("resume_unknown_id.jsonl"));
        assert_eq!(
            unknown_events,
            vec![json!({
                "type": "error",
                "message": "session \"session-does-not-exist\" does not exist; omit --session-id to start a new Session"
            })]
        );

        let (doc_events, doc_state) = parse_fixture_lines(&fixture_text("doc_tool_call.jsonl"));
        assert_eq!(
            events_of_type(&doc_events, "session"),
            vec![&json!({ "type": "session", "native_session_id": DOC_SESSION_ID })]
        );
        assert_eq!(
            joined_text(&doc_events, "thought"),
            "The user wants the files in the current directory; I will list them."
        );
        assert_eq!(
            joined_text(&doc_events, "delta"),
            "I'll list the files in the current directory.\n\nDONE"
        );
        assert_eq!(
            events_of_type(&doc_events, "usage"),
            vec![&json!({
                "type": "usage",
                "input_tokens": 120 + 8192 + 30 + 8384,
                "output_tokens": 45,
                "cache_read_tokens": 8192 + 8384
            })]
        );
        let doc_final = dispatch_json(
            "finalize",
            &json!({ "return_code": 0, "stderr_text": "", "state": doc_state }),
        )
        .unwrap();
        assert_eq!(doc_final["events"], json!([]));

        let full_text = format!("```json\n{}\n```", "中".repeat(4000));
        let truncated_text: String = full_text.chars().take(2730).collect();
        let truncation_lines = [
            json!({ "type": "session", "session_id": "snake-sess-1" }).to_string(),
            json!({ "type": "text", "text": "前置说明" }).to_string(),
            json!({ "type": "text", "text": truncated_text }).to_string(),
            json!({
                "type": "final",
                "sessionId": "snake-sess-1",
                "reason": { "kind": "completed" },
                "text": full_text
            })
            .to_string(),
        ]
        .join("\n");
        let (recovered_events, recovered_state) = parse_fixture_lines(&truncation_lines);
        assert_eq!(recovered_state["session_id"], json!("snake-sess-1"));
        assert_eq!(
            joined_text(&recovered_events, "delta"),
            format!("前置说明\n\n{full_text}")
        );
        assert_eq!(
            events_of_type(&recovered_events, "message"),
            vec![&json!({ "type": "message", "text": full_text })]
        );
    }

    #[test]
    fn handles_http_models_probe_module_provider_and_wasm_abi() {
        let request_spec = dispatch_json(
            "build_list_models_http_request",
            &json!({
                "env": {
                    "DEEPSEEK_API_KEY": "sk-ds-test",
                    "DEEPSEEK_BASE_URL": "https://api.deepseek.com/anthropic/"
                }
            }),
        )
        .unwrap();
        assert_eq!(request_spec["url"], json!("https://api.deepseek.com/v1/models"));
        assert_eq!(
            request_spec["headers"]["Authorization"],
            json!("Bearer sk-ds-test")
        );
        assert_eq!(request_spec["headers"]["x-api-key"], json!("sk-ds-test"));
        assert!(dispatch_json("build_list_models_http_request", &json!({ "env": {} })).is_err());

        let parsed = dispatch_json(
            "parse_models_http_response",
            &json!({
                "body": r#"{"data":[{"id":"deepseek-flash"},{"id":"deepseek-chat"},{"id":"deepseek-flash"}]}"#
            }),
        )
        .unwrap();
        assert_eq!(parsed["models"], json!(["deepseek-flash", "deepseek-chat"]));

        let catalog = dispatch_json("get_module_catalog", &json!({ "cli_version": "0.2.2" })).unwrap();
        assert!(catalog.is_array());
        assert_eq!(catalog[0]["id"], json!("ai.deepseek"));
        assert_eq!(catalog[0]["package"], json!("@deepseek-ai/dsh"));
        assert_eq!(catalog[0]["requires"], json!(["runtime.node"]));

        let specs = dispatch_json(
            "get_module_specs",
            &json!({ "agent": { "features": ["ai"] }, "cli_version": "0.2.2" }),
        )
        .unwrap();
        assert_eq!(specs[0]["requires"], json!(["runtime.node"]));
        assert_eq!(
            dispatch_json(
                "set_module_version",
                &json!({ "module_id": "ai.deepseek", "version": "0.2.2" })
            )
            .unwrap()["version"],
            json!("0.2.2")
        );

        let encoded = encode_wasm_response_bytes(&json!({ "ok": true, "data": "ok" }));
        assert_eq!(encoded.capacity(), encoded.len());
        assert!(!encoded.is_empty());
    }

    #[test]
    fn handles_tool_errors_aborted_final_and_pending_usage_on_finalize() {
        let error_lines = [
            json!({
                "type": "tool_call",
                "callId": "c2",
                "tool": "bash",
                "input": "{1e400}"
            })
            .to_string(),
            json!({
                "type": "tool_result",
                "callId": "c1",
                "status": "error",
                "result": "",
                "error": { "name": "ToolError", "code": "AUTO_REVIEW_DENIED", "reason": "not allowed" }
            })
            .to_string(),
            json!({
                "type": "final",
                "sessionId": "s",
                "reason": { "kind": "aborted", "reason": { "kind": "signal" } },
                "text": ""
            })
            .to_string(),
        ]
        .join("\n");
        let (events, state) = parse_fixture_lines(&error_lines);
        assert_eq!(
            events_of_type(&events, "tool_call")[0]["input"],
            json!("{1e400}")
        );
        assert_eq!(
            events_of_type(&events, "tool_result")[0],
            &json!({
                "type": "tool_result",
                "id": "c1",
                "output": "AUTO_REVIEW_DENIED: not allowed",
                "is_error": true
            })
        );
        assert!(
            events_of_type(&events, "error")[0]["message"]
                .as_str()
                .unwrap()
                .contains("中止")
        );
        let after_abort = dispatch_json(
            "finalize",
            &json!({ "return_code": 1, "stderr_text": "boom", "state": state }),
        )
        .unwrap();
        assert_eq!(after_abort["events"], json!([]));

        let step_line = json!({
            "type": "status",
            "phase": "step_end",
            "usage": { "inputTokens": 5, "outputTokens": 1, "cacheReadTokens": 2 }
        })
        .to_string();
        let (_, pending_state) = parse_fixture_lines(&step_line);
        let flushed = dispatch_json(
            "finalize",
            &json!({ "return_code": 143, "stderr_text": "terminated", "state": pending_state }),
        )
        .unwrap();
        assert_eq!(
            flushed["events"],
            json!([
                { "type": "usage", "input_tokens": 7, "output_tokens": 1, "cache_read_tokens": 2 },
                { "type": "error", "message": "terminated" }
            ])
        );
    }
}
