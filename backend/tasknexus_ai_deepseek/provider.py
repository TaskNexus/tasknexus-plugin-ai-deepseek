"""DeepSeek Harness（dsh）适配器（只依赖标准库，契约见底座 docs/RUNTIME_CONTRACT.md 第 1 节）。

实测版本：@deepseek-ai/dsh 0.2.2-rc.5（官方 npm 包，仓库 github.com/deepseek-ai/deepseek-harness）。

命令：
    dsh --profile headless --json [--session-id <id>] [--permission-mode <preset>]
        [--approval-policy <policy>] [extra_args...] -
末尾的 ``-`` 让 headless 从 stdin 读取任务（已实测）。headless 没有模型参数，
模型来自 profile 配置（默认 deepseek-official / deepseek-flash）。
"""

from __future__ import annotations

import copy
import json
import re
from typing import Any
import urllib.error
import urllib.request

PROVIDER_KEY = "deepseek"
SERVICE_NAME = f"ai.provider.{PROVIDER_KEY}"
DISPLAY_NAME = "DeepSeek（dsh）"
DEFAULT_EXECUTABLE = "dsh"
STDERR_TAIL_CHARS = 2000

OPTION_DEFAULT = "default"
PERMISSION_MODE_CHOICES = (OPTION_DEFAULT, "read-only", "workspace-write", "danger-full-access")
APPROVAL_POLICY_CHOICES = (OPTION_DEFAULT, "ask", "never")
MCP_SERVER_NAME_PATTERN = re.compile(r"^[A-Za-z0-9_-]{1,32}$")
MCP_HTTP_TRANSPORTS = frozenset({"http", "streamable-http", "streamable_http"})

_METADATA: dict[str, Any] = {
    "provider": PROVIDER_KEY,
    "display_name": DISPLAY_NAME,
    "icon": "icon-[ri--deepseek-line]",
    "default_executable": DEFAULT_EXECUTABLE,
    "supports_native_session": True,
    "supports_model_override": True,
    "supports_dynamic_mcp": True,
    "supported_presets": {
        "execution_mode": ["read_only", "workspace_edit", "auto"],
    },
    "suggested_models": [],
    "credential_fields": [
        {
            "key": "DEEPSEEK_API_KEY",
            "label": "API Key",
            "type": "secret",
            "placeholder": "sk-...",
            "description": "留空则使用 Runner HOME 中的 CLI 配置。",
        },
        {
            "key": "DEEPSEEK_BASE_URL",
            "label": "API Base URL",
            "type": "url",
            "placeholder": "https://api.deepseek.com",
            "description": "自定义中转或私有部署地址；留空使用官方默认地址。",
        },
    ],
    "secret_env_keys": ["DEEPSEEK_API_KEY"],
    "option_fields": [
        {
            "key": "permission_mode",
            "label": "权限预设",
            "type": "select",
            "scope": "runtime",
            "choices": [
                {"value": OPTION_DEFAULT, "label": "默认（profile 默认 workspace-write）"},
                {"value": "read-only", "label": "只读"},
                {"value": "workspace-write", "label": "可写工作目录"},
                {"value": "danger-full-access", "label": "完全访问，不经确认（危险）"},
            ],
            "default": OPTION_DEFAULT,
            "dangerous_values": ["danger-full-access"],
            "description": (
                "对应 --permission-mode，选「默认」时不传该参数。"
                "danger-full-access 关闭文件沙箱且不再请求确认，Agent 可以执行任意命令、修改任意文件，"
                "只应在隔离的 Runner 中使用。"
            ),
        },
        {
            "key": "approval_policy",
            "label": "确认策略",
            "type": "select",
            "scope": "runtime",
            "choices": [
                {"value": OPTION_DEFAULT, "label": "默认（跟随权限预设）"},
                {"value": "ask", "label": "ask：需要确认"},
                {"value": "never", "label": "never：需要确认的调用直接拒绝"},
            ],
            "default": OPTION_DEFAULT,
            "dangerous_values": [],
            "description": (
                "对应 --approval-policy，在权限预设之后生效。headless 没有交互确认通道，"
                "never 会直接拒绝需要人工确认的工具调用。"
            ),
        },
    ],
}


def _tail(text: str, limit: int = STDERR_TAIL_CHARS) -> str:
    stripped = str(text or "").strip()
    if len(stripped) <= limit:
        return stripped
    return stripped[-limit:]


def _string_list(value: Any, field_name: str) -> list[str]:
    if value in (None, ""):
        return []
    if not isinstance(value, (list, tuple)):
        raise ValueError(f"{field_name} 必须是字符串列表。")
    return [str(item) for item in value]


def _select(options: dict, key: str, choices: tuple[str, ...], label: str) -> str:
    value = str(options.get(key) or OPTION_DEFAULT).strip()
    if value not in choices:
        raise ValueError(f"不支持的 DeepSeek {label}：{value}")
    return value


def _int_or_none(value: Any) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, float):
        return int(value)
    return None


def _build_mcp_patch_yaml(mcp_servers: list[dict[str, Any]]) -> str:
    lines = ["- insert:"]
    seen_names: set[str] = set()
    for index, server in enumerate(mcp_servers):
        if not isinstance(server, dict):
            raise ValueError("mcp_servers 元素必须是对象。")
        server_name = str(server.get("name") or "").strip()
        if not MCP_SERVER_NAME_PATTERN.match(server_name):
            raise ValueError(f"不支持的 DeepSeek MCP 服务名称：{server_name}")
        if server_name in seen_names:
            raise ValueError(f"重复的 DeepSeek MCP 服务名称：{server_name}")
        seen_names.add(server_name)
        transport = str(server.get("transport") or "http").strip().lower()
        if transport not in MCP_HTTP_TRANSPORTS:
            raise ValueError(f"DeepSeek 暂不支持的 MCP 传输类型：{transport}")
        url = str(server.get("url") or "").strip()
        if not url.startswith(("http://", "https://")):
            raise ValueError(f"无效的 DeepSeek MCP 服务地址：{url}")
        headers = server.get("headers") or {}
        if not isinstance(headers, dict):
            raise ValueError(f"DeepSeek MCP 服务 {server_name} 的 headers 必须是对象。")
        lines.append(f'    - id: {json.dumps(f"tn-mcp-{index}", ensure_ascii=False)}')
        lines.append('      name: "@deepseek-ai/dsh-mcp-client"')
        lines.append("      config:")
        lines.append('        transport: "streamable-http"')
        lines.append(f"        serverName: {json.dumps(server_name, ensure_ascii=False)}")
        lines.append(f"        url: {json.dumps(url, ensure_ascii=False)}")
        if headers:
            lines.append("        headers:")
            for header_key, header_value in headers.items():
                key_text = str(header_key or "").strip()
                if not key_text:
                    continue
                lines.append(
                    f"          {json.dumps(key_text, ensure_ascii=False)}: {json.dumps(str(header_value), ensure_ascii=False)}"
                )
    return "\n".join(lines) + "\n"


def _reason_error(reason: Any) -> str | None:
    """把 final.reason 转成错误文本；completed 或缺失返回 None。"""
    if not isinstance(reason, dict):
        return None
    kind = str(reason.get("kind") or "")
    if kind == "completed":
        return None
    if kind == "error":
        error = reason.get("error") if isinstance(reason.get("error"), dict) else {}
        message = str(error.get("message") or "").strip()
        code = str(error.get("code") or "").strip()
        if code and message:
            return f"{code}: {message}"
        return message or code or f"{DISPLAY_NAME} 运行失败。"
    if kind == "aborted":
        return f"{DISPLAY_NAME} 运行被中止。"
    if kind == "max-tokens":
        return f"{DISPLAY_NAME} 输出达到 token 上限。"
    if kind == "blocked":
        return f"{DISPLAY_NAME} 运行被拦截（blocked）。"
    return f"{DISPLAY_NAME} 运行未完成（{kind or 'unknown'}）。"


class DeepSeekProvider:
    """无状态 Provider，解析状态保存在 ``create_parse_state()`` 返回的 dict 中。"""

    def get_metadata(self) -> dict:
        return copy.deepcopy(_METADATA)

    def resolve_presets(self, presets: dict) -> dict:
        resolved: dict[str, Any] = {}
        execution_mode = str(presets.get("execution_mode") or "").strip()
        mode_map = {
            "read_only": "read-only",
            "workspace_edit": "workspace-write",
            "auto": "danger-full-access",
        }
        if execution_mode in mode_map:
            resolved["permission_mode"] = mode_map[execution_mode]
        return resolved

    def create_parse_state(self) -> dict:
        return {
            "session_id": "",
            "error_emitted": False,
            "text_emitted": False,
            "last_text": "",
            "usage": {},
            "usage_emitted": False,
        }

    def build_version_command(self, executable: str) -> list[str]:
        return [str(executable or DEFAULT_EXECUTABLE), "--version"]

    def build_list_models_http_request(self, env: dict[str, str]) -> dict[str, Any]:
        api_key = str(env.get("DEEPSEEK_API_KEY") or "").strip()
        if not api_key:
            raise ValueError("未配置 DEEPSEEK_API_KEY，无法从 DeepSeek 接口拉取模型列表。")
        base_url = str(env.get("DEEPSEEK_BASE_URL") or "https://api.deepseek.com").strip().rstrip("/")
        if base_url.endswith("/anthropic"):
            base_url = base_url[: -len("/anthropic")].rstrip("/")
        url = f"{base_url}/models" if base_url.endswith("/v1") else f"{base_url}/v1/models"
        return {
            "url": url,
            "headers": {
                "Accept": "application/json",
                "Authorization": f"Bearer {api_key}",
                "x-api-key": api_key,
            },
            "timeout_seconds": 15,
        }

    def parse_models_http_response(self, body: str) -> list[str]:
        try:
            payload = json.loads(body)
        except ValueError:
            return []
        items = payload.get("data") if isinstance(payload, dict) else payload
        if not isinstance(items, list):
            return []
        models: list[str] = []
        for item in items:
            if isinstance(item, dict) and item.get("id"):
                models.append(str(item["id"]).strip())
            elif isinstance(item, str) and item.strip():
                models.append(item.strip())
        return list(dict.fromkeys(models))

    def list_models(self, request: dict) -> list[str]:
        env = request.get("env") if isinstance(request.get("env"), dict) else {}
        spec = self.build_list_models_http_request(env)
        timeout = float(request.get("timeout_seconds") or spec["timeout_seconds"])
        proxy_url = str(request.get("proxy_url") or "").strip()
        http_request = urllib.request.Request(spec["url"], headers=spec["headers"], method="GET")
        open_request = (
            urllib.request.build_opener(urllib.request.ProxyHandler({"http": proxy_url, "https": proxy_url})).open
            if proxy_url
            else urllib.request.urlopen
        )
        try:
            with open_request(http_request, timeout=timeout) as response:
                body = response.read().decode("utf-8")
        except urllib.error.HTTPError as exc:
            raise RuntimeError(f"拉取 DeepSeek 模型列表失败（HTTP {exc.code}）。") from exc
        except (urllib.error.URLError, TimeoutError, OSError) as exc:
            raise RuntimeError(f"拉取 DeepSeek 模型列表失败：{exc}") from exc
        return self.parse_models_http_response(body)

    def build_command(self, request: dict) -> dict:
        prompt = str(request.get("prompt") or "")
        executable = str(request.get("executable") or "").strip() or DEFAULT_EXECUTABLE
        model = str(request.get("model") or "").strip()
        session_id = str(request.get("native_session_id") or "").strip()
        extra_args = _string_list(request.get("extra_args"), "extra_args")
        options = request.get("options") or {}
        if not isinstance(options, dict):
            raise ValueError("options 必须是对象。")
        permission_mode = _select(options, "permission_mode", PERMISSION_MODE_CHOICES, "权限预设")
        approval_policy = _select(options, "approval_policy", APPROVAL_POLICY_CHOICES, "确认策略")
        if model and not re.match(r"^[A-Za-z0-9][A-Za-z0-9._:/-]{0,127}$", model):
            raise ValueError(f"不支持的 DeepSeek 模型名称：{model}")

        mcp_servers = request.get("mcp_servers") or []
        if not isinstance(mcp_servers, list):
            raise ValueError("mcp_servers 必须是列表。")
        temp_files: list[dict[str, str]] = []
        argv = [executable, "--profile", "headless"]
        runtime_dir = str(request.get("runtime_dir") or "").strip().rstrip("/")
        if model:
            if not runtime_dir:
                raise ValueError("指定 DeepSeek 模型时缺少 runtime_dir。")
            patch_rel_path = "dsh_model_patch.yaml"
            patch_content = (
                "- id: agent-default-model\n"
                "  config:\n"
                "    provider: deepseek-official\n"
                f"    model: {json.dumps(model, ensure_ascii=False)}\n"
            )
            temp_files.append({"rel_path": patch_rel_path, "content": patch_content, "mode": "0600"})
            argv += ["--patch", f"{runtime_dir}/{patch_rel_path}"]
        if mcp_servers:
            if not runtime_dir:
                raise ValueError("挂载 DeepSeek 动态 MCP 时缺少 runtime_dir。")
            mcp_patch_rel_path = "dsh_mcp_patch.yaml"
            mcp_patch_content = _build_mcp_patch_yaml(mcp_servers)
            temp_files.append({"rel_path": mcp_patch_rel_path, "content": mcp_patch_content, "mode": "0600"})
            argv += ["--patch", f"{runtime_dir}/{mcp_patch_rel_path}"]
        argv.append("--json")
        if session_id:
            argv += ["--session-id", session_id]
        if permission_mode != OPTION_DEFAULT:
            argv += ["--permission-mode", permission_mode]
        if approval_policy != OPTION_DEFAULT:
            argv += ["--approval-policy", approval_policy]
        argv += extra_args
        argv.append("-")
        result: dict[str, Any] = {"argv": argv, "stdin": prompt}
        if temp_files:
            result["temp_files"] = temp_files
        return result

    # ------------------------------------------------------------------ parse

    def parse_stdout_line(self, line: str, state: dict) -> list[dict]:
        try:
            text = str(line or "").strip()
            if not text:
                return []
            payload = json.loads(text)
        except (TypeError, ValueError):
            return []
        if not isinstance(payload, dict):
            return []
        try:
            return self._dispatch(payload, state)
        except Exception:  # noqa: BLE001 - 契约要求无法解析的行返回 []
            return []

    def finalize(self, return_code: int, stderr_text: str, state: dict) -> list[dict]:
        events = self._flush_usage(state)
        if return_code == 0 or state.get("error_emitted"):
            return events
        message = _tail(stderr_text) or f"{DISPLAY_NAME} 进程异常退出（退出码 {return_code}）。"
        state["error_emitted"] = True
        events.append({"type": "error", "message": message})
        return events

    # --------------------------------------------------------------- helpers

    def _dispatch(self, payload: dict, state: dict) -> list[dict]:
        event_type = payload.get("type")
        if event_type == "session":
            return self._session_event(payload.get("sessionId"), state)
        if event_type == "text":
            return self._text_event(payload.get("text"), state)
        if event_type == "thinking":
            thinking = payload.get("text")
            return [{"type": "thought", "text": thinking}] if isinstance(thinking, str) and thinking else []
        if event_type == "tool_call":
            return [
                {
                    "type": "tool_call",
                    "id": str(payload.get("callId") or ""),
                    "name": str(payload.get("tool") or "tool"),
                    "input": payload.get("input") if payload.get("input") is not None else {},
                }
            ]
        if event_type == "tool_result":
            return [self._tool_result_event(payload)]
        if event_type == "status":
            if payload.get("phase") == "step_end":
                self._add_usage(payload.get("usage"), state)
            return []
        if event_type == "final":
            return self._final_event(payload, state)
        if event_type == "error":
            message = str(payload.get("message") or "").strip() or f"{DISPLAY_NAME} 运行失败。"
            state["error_emitted"] = True
            return [{"type": "error", "message": message}]
        return []

    @staticmethod
    def _session_event(session_id: Any, state: dict) -> list[dict]:
        value = str(session_id or "").strip()
        if not value or state.get("session_id"):
            return []
        state["session_id"] = value
        return [{"type": "session", "native_session_id": value}]

    @staticmethod
    def _text_event(text: Any, state: dict) -> list[dict]:
        if not isinstance(text, str) or not text:
            return []
        raw_text = text
        if state.get("text_emitted"):
            text = "\n\n" + text
        state["text_emitted"] = True
        state["last_text"] = raw_text
        return [{"type": "delta", "text": text}]

    @staticmethod
    def _tool_result_event(payload: dict) -> dict:
        output = payload.get("result")
        output = output if isinstance(output, str) else ("" if output is None else json.dumps(output, ensure_ascii=False))
        is_error = payload.get("status") == "error"
        error = payload.get("error")
        if isinstance(error, dict):
            is_error = True
            detail = ": ".join(str(error.get(key)) for key in ("code", "reason") if error.get(key))
            detail = detail or str(error.get("name") or "")
            if detail and detail not in output:
                output = f"{output}\n{detail}" if output else detail
        return {
            "type": "tool_result",
            "id": str(payload.get("callId") or ""),
            "output": output,
            "is_error": bool(is_error),
        }

    @staticmethod
    def _add_usage(usage: Any, state: dict) -> None:
        if not isinstance(usage, dict):
            return
        total = state.setdefault("usage", {})
        for key in ("inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens"):
            value = _int_or_none(usage.get(key))
            if value is not None:
                total[key] = total.get(key, 0) + value

    @staticmethod
    def _flush_usage(state: dict) -> list[dict]:
        usage = state.get("usage") or {}
        if state.get("usage_emitted") or not usage:
            return []
        state["usage_emitted"] = True
        event: dict[str, Any] = {"type": "usage"}
        # dsh 的计数互不重叠：inputTokens 只含未命中缓存的输入。契约的 input_tokens 是全部输入。
        if any(key in usage for key in ("inputTokens", "cacheReadTokens", "cacheWriteTokens")):
            event["input_tokens"] = (
                usage.get("inputTokens", 0) + usage.get("cacheReadTokens", 0) + usage.get("cacheWriteTokens", 0)
            )
        if "outputTokens" in usage:
            event["output_tokens"] = usage["outputTokens"]
        if "cacheReadTokens" in usage:
            event["cache_read_tokens"] = usage["cacheReadTokens"]
        return [event]

    def _final_event(self, payload: dict, state: dict) -> list[dict]:
        events = self._session_event(payload.get("sessionId"), state)
        text = payload.get("text")
        if isinstance(text, str) and text:
            last_text = str(state.get("last_text") or "")
            if last_text and text.startswith(last_text) and len(text) > len(last_text):
                events.append({"type": "delta", "text": text[len(last_text) :]})
                state["last_text"] = text
            events.append({"type": "message", "text": text})
        events += self._flush_usage(state)
        error = _reason_error(payload.get("reason"))
        if error and not state.get("error_emitted"):
            state["error_emitted"] = True
            events.append({"type": "error", "message": error})
        return events
