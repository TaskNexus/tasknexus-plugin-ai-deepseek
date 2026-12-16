"""DeepSeek Harness（dsh）Provider 测试。

只导入 provider，可脱离宿主运行：在 backend 目录执行
    python -m unittest tasknexus_ai_deepseek.tests -v
fixtures/*_no_key.jsonl、resume_unknown_id.jsonl 是 dsh 0.2.2-rc.5 的真实 stdout；
doc_tool_call.jsonl 按官方源码 json-stream.ts 手写（见 fixtures/README.md）。
"""

import json
import unittest
from pathlib import Path

from .provider import APPROVAL_POLICY_CHOICES, PERMISSION_MODE_CHOICES, SERVICE_NAME, DeepSeekProvider

FIXTURES = Path(__file__).resolve().parent / "fixtures"
RECORDED_SESSION_ID = "session-80410a18-1c36-4a6c-91af-e72162bad7c9"
DOC_SESSION_ID = "session-0c1d2e3f-4a5b-4c6d-8e7f-001122334455"
MISSING_KEY_PREFIX = "MISSING_CREDENTIAL: llm-deepseek: no API key"


def _request(**overrides):
    request = {
        "prompt": "只回复 OK",
        "executable": "dsh",
        "model": "",
        "native_session_id": "",
        "extra_args": [],
        "options": {},
    }
    request.update(overrides)
    return request


def _parse_lines(lines):
    provider = DeepSeekProvider()
    state = provider.create_parse_state()
    events = []
    for line in lines:
        events.extend(provider.parse_stdout_line(line, state))
    return events, state


def _parse_fixture(name):
    return _parse_lines((FIXTURES / name).read_text(encoding="utf-8").splitlines())


def _of(events, event_type):
    return [event for event in events if event["type"] == event_type]


def _joined(events, event_type):
    return "".join(event["text"] for event in _of(events, event_type))


class MetadataTests(unittest.TestCase):
    def test_service_name(self):
        self.assertEqual(SERVICE_NAME, "ai.provider.deepseek")

    def test_metadata_fields(self):
        metadata = DeepSeekProvider().get_metadata()
        self.assertEqual(metadata["provider"], "deepseek")
        self.assertEqual(metadata["display_name"], "DeepSeek（dsh）")
        self.assertEqual(metadata["icon"], "icon-[ri--deepseek-line]")
        self.assertEqual(metadata["default_executable"], "dsh")
        self.assertTrue(metadata["supports_native_session"])
        self.assertTrue(metadata["supports_model_override"])
        self.assertEqual(metadata["secret_env_keys"], ["DEEPSEEK_API_KEY"])
        self.assertEqual(
            {field["key"]: field["type"] for field in metadata["credential_fields"]},
            {
                "DEEPSEEK_API_KEY": "secret",
                "DEEPSEEK_BASE_URL": "url",
            },
        )
        fields = {field["key"]: field for field in metadata["option_fields"]}
        self.assertEqual(fields["permission_mode"]["dangerous_values"], ["danger-full-access"])
        self.assertEqual(
            [choice["value"] for choice in fields["permission_mode"]["choices"]], list(PERMISSION_MODE_CHOICES)
        )
        self.assertEqual(
            [choice["value"] for choice in fields["approval_policy"]["choices"]], list(APPROVAL_POLICY_CHOICES)
        )
        for field in fields.values():
            self.assertEqual(field["default"], "default")

    def test_metadata_is_a_copy(self):
        provider = DeepSeekProvider()
        provider.get_metadata()["option_fields"].clear()
        self.assertEqual(len(provider.get_metadata()["option_fields"]), 2)

    def test_version_command(self):
        self.assertEqual(DeepSeekProvider().build_version_command("/usr/local/bin/dsh"), ["/usr/local/bin/dsh", "--version"])
        self.assertEqual(DeepSeekProvider().build_version_command(""), ["dsh", "--version"])

    def test_option_scope_and_presets(self):
        provider = DeepSeekProvider()
        metadata = provider.get_metadata()
        self.assertEqual(
            {f["key"]: f["scope"] for f in metadata["option_fields"]},
            {"permission_mode": "runtime", "approval_policy": "runtime"},
        )
        self.assertEqual(metadata["supported_presets"], {"execution_mode": ["read_only", "workspace_edit", "auto"]})
        self.assertEqual(provider.resolve_presets({"execution_mode": "read_only"}), {"permission_mode": "read-only"})
        self.assertEqual(provider.resolve_presets({"execution_mode": "workspace_edit"}), {"permission_mode": "workspace-write"})
        self.assertEqual(provider.resolve_presets({"execution_mode": "auto"}), {"permission_mode": "danger-full-access"})


class BuildCommandTests(unittest.TestCase):
    BASE = ["dsh", "--profile", "headless", "--json"]

    def test_first_turn_uses_stdin(self):
        command = DeepSeekProvider().build_command(_request())
        self.assertEqual(command["argv"], self.BASE + ["-"])
        self.assertEqual(command["stdin"], "只回复 OK")

    def test_prompt_never_in_argv(self):
        command = DeepSeekProvider().build_command(_request(prompt="--help 不是参数"))
        self.assertNotIn("--help 不是参数", command["argv"])
        self.assertEqual(command["stdin"], "--help 不是参数")

    def test_resume_options_and_extra_args_order(self):
        command = DeepSeekProvider().build_command(
            _request(
                executable="/opt/bin/dsh",
                native_session_id=RECORDED_SESSION_ID,
                extra_args=["--add-dir", "/data/workspaces/1/.git"],
                options={"permission_mode": "read-only", "approval_policy": "never"},
            )
        )
        self.assertEqual(
            command["argv"],
            ["/opt/bin/dsh"]
            + self.BASE[1:]
            + [
                "--session-id",
                RECORDED_SESSION_ID,
                "--permission-mode",
                "read-only",
                "--approval-policy",
                "never",
                "--add-dir",
                "/data/workspaces/1/.git",
                "-",
            ],
        )

    def test_model_uses_patch_temp_file_before_app_args(self):
        command = DeepSeekProvider().build_command(
            _request(model="deepseek-v4-pro", runtime_dir="/data/workspaces/1/.tn_runtime/9")
        )
        self.assertEqual(
            command["argv"],
            [
                "dsh",
                "--profile",
                "headless",
                "--patch",
                "/data/workspaces/1/.tn_runtime/9/dsh_model_patch.yaml",
                "--json",
                "-",
            ],
        )
        self.assertEqual(len(command["temp_files"]), 1)
        self.assertEqual(command["temp_files"][0]["rel_path"], "dsh_model_patch.yaml")
        self.assertIn("provider: deepseek-official", command["temp_files"][0]["content"])
        self.assertIn('model: "deepseek-v4-pro"', command["temp_files"][0]["content"])

    def test_model_requires_runtime_dir_and_rejects_invalid_name(self):
        provider = DeepSeekProvider()
        with self.assertRaises(ValueError):
            provider.build_command(_request(model="deepseek-v4-pro"))
        with self.assertRaises(ValueError):
            provider.build_command(_request(model="--bad", runtime_dir="/data/workspaces/1/.tn_runtime/9"))

    def test_default_options_are_not_passed(self):
        command = DeepSeekProvider().build_command(
            _request(options={"permission_mode": "default", "approval_policy": "default"})
        )
        self.assertEqual(command["argv"], self.BASE + ["-"])

    def test_dangerous_permission_mode(self):
        command = DeepSeekProvider().build_command(_request(options={"permission_mode": "danger-full-access"}))
        self.assertEqual(command["argv"][-3:], ["--permission-mode", "danger-full-access", "-"])

    def test_invalid_options_rejected(self):
        provider = DeepSeekProvider()
        with self.assertRaises(ValueError):
            provider.build_command(_request(options={"permission_mode": "auto"}))
        with self.assertRaises(ValueError):
            provider.build_command(_request(options={"approval_policy": "always"}))
        with self.assertRaises(ValueError):
            provider.build_command(_request(options="yolo"))
        with self.assertRaises(ValueError):
            provider.build_command(_request(extra_args="--json"))

    def test_empty_executable_falls_back_to_default(self):
        command = DeepSeekProvider().build_command(_request(executable=""))
        self.assertEqual(command["argv"][0], "dsh")


class RecordedFixtureTests(unittest.TestCase):
    def test_first_turn_missing_key(self):
        events, state = _parse_fixture("first_turn_no_key.jsonl")
        self.assertEqual(events[0], {"type": "session", "native_session_id": RECORDED_SESSION_ID})
        self.assertEqual(_of(events, "delta"), [])
        self.assertEqual(_of(events, "message"), [])
        self.assertEqual(_of(events, "usage"), [])
        errors = _of(events, "error")
        self.assertEqual(len(errors), 1)
        self.assertTrue(errors[0]["message"].startswith(MISSING_KEY_PREFIX))
        stderr = (FIXTURES / "first_turn_no_key.stderr.txt").read_text(encoding="utf-8")
        self.assertEqual(DeepSeekProvider().finalize(1, stderr, state), [])

    def test_resume_keeps_session_id(self):
        events, _ = _parse_fixture("resume_no_key.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": RECORDED_SESSION_ID}])
        self.assertEqual(len(_of(events, "error")), 1)

    def test_resume_unknown_id(self):
        events, state = _parse_fixture("resume_unknown_id.jsonl")
        self.assertEqual(
            events,
            [{
                "type": "error",
                "message": 'session "session-does-not-exist" does not exist; omit --session-id to start a new Session',
            }],
        )
        self.assertEqual(DeepSeekProvider().finalize(1, "dsh: ...", state), [])


class DocFixtureTests(unittest.TestCase):
    def test_tool_call_run(self):
        events, state = _parse_fixture("doc_tool_call.jsonl")
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": DOC_SESSION_ID}])
        self.assertEqual(_joined(events, "thought"), "The user wants the files in the current directory; I will list them.")
        self.assertEqual(_joined(events, "delta"), "I'll list the files in the current directory.\n\nDONE")
        self.assertEqual(
            _of(events, "tool_call"),
            [{"type": "tool_call", "id": "call_00_list", "name": "list_dir", "input": {"path": "."}}],
        )
        self.assertEqual(
            _of(events, "tool_result"),
            [{"type": "tool_result", "id": "call_00_list", "output": "README.md\nsrc/", "is_error": False}],
        )
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": "DONE"}])
        self.assertEqual(
            _of(events, "usage"),
            [{"type": "usage", "input_tokens": 120 + 8192 + 30 + 8384, "output_tokens": 45, "cache_read_tokens": 8192 + 8384}],
        )
        self.assertEqual(_of(events, "error"), [])
        ordered = [event["type"] for event in events if event["type"] in ("tool_call", "tool_result", "message", "usage")]
        self.assertEqual(ordered, ["tool_call", "tool_result", "message", "usage"])
        self.assertEqual(DeepSeekProvider().finalize(0, "", state), [])


class LineParseTests(unittest.TestCase):
    def test_unparseable_lines_return_empty(self):
        provider = DeepSeekProvider()
        state = provider.create_parse_state()
        for line in [
            "",
            "   ",
            "not json",
            "{broken",
            "[1, 2]",
            "42",
            '{"type": "unknown"}',
            '{"type": "status", "phase": "turn_start", "turn": 1}',
            '{"type": "status", "phase": "step_end", "usage": "oops"}',
            '{"type": "text", "text": 5}',
            '{"type": "thinking", "text": ""}',
            '{"type": "session"}',
        ]:
            self.assertEqual(provider.parse_stdout_line(line, state), [], line)
        self.assertEqual(provider.parse_stdout_line(None, state), [])

    def test_session_emitted_once(self):
        events, _ = _parse_lines([
            json.dumps({"type": "session", "sessionId": "s-1", "cwd": "/w"}),
            json.dumps({"type": "session", "sessionId": "s-2", "cwd": "/w"}),
            json.dumps({"type": "final", "sessionId": "s-3", "reason": {"kind": "completed"}, "text": "ok"}),
        ])
        self.assertEqual(_of(events, "session"), [{"type": "session", "native_session_id": "s-1"}])

    def test_tool_result_error(self):
        events, _ = _parse_lines([json.dumps({
            "type": "tool_result",
            "callId": "c1",
            "status": "error",
            "result": "",
            "error": {"name": "ToolError", "code": "AUTO_REVIEW_DENIED", "reason": "not allowed"},
        })])
        self.assertEqual(
            events,
            [{"type": "tool_result", "id": "c1", "output": "AUTO_REVIEW_DENIED: not allowed", "is_error": True}],
        )

    def test_tool_call_raw_string_input(self):
        events, _ = _parse_lines([json.dumps({"type": "tool_call", "callId": "c2", "tool": "bash", "input": "{1e400}"})])
        self.assertEqual(events, [{"type": "tool_call", "id": "c2", "name": "bash", "input": "{1e400}"}])

    def test_aborted_final_is_error(self):
        events, state = _parse_lines([json.dumps({
            "type": "final", "sessionId": "s", "reason": {"kind": "aborted", "reason": {"kind": "signal"}}, "text": "",
        })])
        self.assertEqual(_of(events, "error")[0]["type"], "error")
        self.assertIn("中止", _of(events, "error")[0]["message"])
        self.assertEqual(DeepSeekProvider().finalize(1, "boom", state), [])

    def test_usage_without_cache_fields(self):
        events, _ = _parse_lines([
            json.dumps({"type": "status", "phase": "step_end", "turn": 1, "step": 1,
                        "usage": {"inputTokens": 10, "outputTokens": 3}}),
            json.dumps({"type": "final", "sessionId": "s", "reason": {"kind": "completed"}, "text": "hi"}),
        ])
        self.assertEqual(_of(events, "usage"), [{"type": "usage", "input_tokens": 10, "output_tokens": 3}])

    def test_final_appends_missing_delta_tail_when_text_event_was_truncated(self):
        full_text = "```json\n" + ("中" * 4000) + "\n```"
        truncated_text = full_text[:2730]
        events, _ = _parse_lines([
            json.dumps({"type": "text", "text": "前置说明"}),
            json.dumps({"type": "text", "text": truncated_text}),
            json.dumps({"type": "final", "sessionId": "s", "reason": {"kind": "completed"}, "text": full_text}),
        ])
        self.assertEqual(_joined(events, "delta"), "前置说明\n\n" + full_text)
        self.assertEqual(_of(events, "message"), [{"type": "message", "text": full_text}])


class FinalizeTests(unittest.TestCase):
    def test_success_returns_nothing(self):
        provider = DeepSeekProvider()
        self.assertEqual(provider.finalize(0, "dsh: reasoning: ...", provider.create_parse_state()), [])

    def test_non_zero_exit_uses_stderr_tail(self):
        provider = DeepSeekProvider()
        stderr = "x" * 5000 + "dsh: TRANSPORT: fetch failed"
        events = provider.finalize(1, stderr, provider.create_parse_state())
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["type"], "error")
        self.assertTrue(events[0]["message"].endswith("dsh: TRANSPORT: fetch failed"))
        self.assertLessEqual(len(events[0]["message"]), 2000)

    def test_non_zero_exit_without_stderr(self):
        provider = DeepSeekProvider()
        events = provider.finalize(137, "", provider.create_parse_state())
        self.assertEqual(events[0]["type"], "error")
        self.assertIn("137", events[0]["message"])

    def test_pending_usage_flushed_when_no_final(self):
        provider = DeepSeekProvider()
        state = provider.create_parse_state()
        provider.parse_stdout_line(json.dumps({
            "type": "status", "phase": "step_end", "usage": {"inputTokens": 5, "outputTokens": 1, "cacheReadTokens": 2},
        }), state)
        events = provider.finalize(143, "terminated", state)
        self.assertEqual(
            events,
            [
                {"type": "usage", "input_tokens": 7, "output_tokens": 1, "cache_read_tokens": 2},
                {"type": "error", "message": "terminated"},
            ],
        )


    def test_dynamic_mcp_generates_patch_temp_file_and_validates(self):
        provider = DeepSeekProvider()
        self.assertTrue(provider.get_metadata()["supports_dynamic_mcp"])
        command = provider.build_command(
            _request(
                model="deepseek-flash",
                runtime_dir="__TN_RUNTIME_DIR__",
                mcp_servers=[
                    {
                        "name": "tasknexus",
                        "transport": "http",
                        "url": "https://tn.example.com/mcp",
                        "headers": {
                            "Authorization": "Bearer tnpat_secret",
                            "X-TaskNexus-MCP-Tools": "autotest_perf_*",
                        },
                    }
                ],
            )
        )
        self.assertEqual(
            command["argv"],
            [
                "dsh",
                "--profile",
                "headless",
                "--patch",
                "__TN_RUNTIME_DIR__/dsh_model_patch.yaml",
                "--patch",
                "__TN_RUNTIME_DIR__/dsh_mcp_patch.yaml",
                "--json",
                "-",
            ],
        )
        mcp_file = next(item for item in command["temp_files"] if item["rel_path"] == "dsh_mcp_patch.yaml")
        self.assertEqual(mcp_file["mode"], "0600")
        self.assertIn("- insert:", mcp_file["content"])
        self.assertIn('name: "@deepseek-ai/dsh-mcp-client"', mcp_file["content"])
        self.assertIn('transport: "streamable-http"', mcp_file["content"])
        self.assertIn('serverName: "tasknexus"', mcp_file["content"])
        self.assertIn('url: "https://tn.example.com/mcp"', mcp_file["content"])
        self.assertIn('"Authorization": "Bearer tnpat_secret"', mcp_file["content"])
        self.assertIn('"X-TaskNexus-MCP-Tools": "autotest_perf_*"', mcp_file["content"])

        with self.assertRaises(ValueError):
            provider.build_command(_request(mcp_servers=[{"name": "tasknexus", "url": "http://x"}]))
        with self.assertRaises(ValueError):
            provider.build_command(
                _request(
                    runtime_dir="__TN_RUNTIME_DIR__",
                    mcp_servers=[{"name": "bad name!", "url": "http://x"}],
                )
            )
        with self.assertRaises(ValueError):
            provider.build_command(
                _request(
                    runtime_dir="__TN_RUNTIME_DIR__",
                    mcp_servers=[{"name": "tasknexus", "transport": "stdio", "url": "http://x"}],
                )
            )


class ListModelsTests(unittest.TestCase):
    def test_list_models_queries_deepseek_endpoint(self):
        from unittest.mock import patch

        class FakeResponse:
            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def read(self):
                return json.dumps({
                    "data": [
                        {"id": "deepseek-flash"},
                        {"id": "deepseek-v4-pro"},
                        {"id": "deepseek-flash"},
                    ]
                }).encode("utf-8")

        captured = {}

        def fake_urlopen(request, timeout=None):
            captured["url"] = request.full_url
            captured["headers"] = dict(request.header_items())
            return FakeResponse()

        with patch("urllib.request.urlopen", side_effect=fake_urlopen):
            models = DeepSeekProvider().list_models({
                "env": {
                    "DEEPSEEK_API_KEY": "sk-ds-test",
                    "DEEPSEEK_BASE_URL": "https://api.deepseek.com",
                },
            })
        self.assertEqual(models, ["deepseek-flash", "deepseek-v4-pro"])
        self.assertEqual(captured["url"], "https://api.deepseek.com/v1/models")
        self.assertEqual(captured["headers"]["Authorization"], "Bearer sk-ds-test")
        self.assertEqual(captured["headers"]["X-api-key"], "sk-ds-test")

    def test_list_models_raises_without_api_key(self):
        with self.assertRaises(ValueError):
            DeepSeekProvider().list_models({"env": {}})

    def test_build_list_models_http_request_and_parse_response(self):
        provider = DeepSeekProvider()
        spec = provider.build_list_models_http_request({
            "DEEPSEEK_API_KEY": "sk-ds-test",
            "DEEPSEEK_BASE_URL": "https://api.deepseek.com/anthropic/",
        })
        self.assertEqual(spec["url"], "https://api.deepseek.com/v1/models")
        self.assertEqual(spec["headers"]["Authorization"], "Bearer sk-ds-test")
        self.assertEqual(spec["headers"]["x-api-key"], "sk-ds-test")
        models = provider.parse_models_http_response(
            json.dumps({"data": [{"id": "deepseek-flash"}, {"id": "deepseek-chat"}, {"id": "deepseek-flash"}]})
        )
        self.assertEqual(models, ["deepseek-flash", "deepseek-chat"])
        self.assertEqual(provider.parse_models_http_response("not-json"), [])


class ModuleProviderTests(unittest.TestCase):
    def test_set_module_version_and_after_save(self):
        import importlib
        import sys
        import types
        from unittest import mock

        stored = {}

        class FakeRecord:
            def __init__(self, config):
                self.config = config

        class FakeManager:
            def filter(self, plugin_id):
                record = FakeRecord(dict(stored[plugin_id])) if plugin_id in stored else None
                return mock.Mock(first=lambda: record)

            def update_or_create(self, plugin_id, defaults):
                stored[plugin_id] = dict(defaults["config"])
                return FakeRecord(dict(stored[plugin_id])), True

        fake_models = types.ModuleType("plugin_system.models")
        fake_models.PluginGlobalConfig = types.SimpleNamespace(objects=FakeManager())
        fake_modules = mock.Mock()
        fake_modules.list_agents.return_value = [
            {"id": 1, "status": "ONLINE", "features": ["ai"]},
            {"id": 2, "status": "OFFLINE", "features": ["ai"]},
        ]
        fake_services = types.ModuleType("plugin_system.sdk.services")
        fake_services.get_service = lambda name: fake_modules if name == "client_agent.modules" else None

        patches = {
            "plugin_system.models": fake_models,
            "plugin_system.sdk.services": fake_services,
        }
        stubbed_base = "plugin_system.base" not in sys.modules
        if stubbed_base:
            class FakeHandler:
                def normalize_config(self, value):
                    return dict(value)

            fake_base = types.ModuleType("plugin_system.base")
            fake_base.PluginGlobalConfigHandler = FakeHandler
            fake_base.TaskNexusPlugin = object
            patches["plugin_system"] = types.ModuleType("plugin_system")
            patches["plugin_system.base"] = fake_base
            patches["plugin_system.sdk"] = types.ModuleType("plugin_system.sdk")

        module_name = f"{__package__}.plugin"
        try:
            with mock.patch.dict(sys.modules, patches):
                plugin_module = importlib.import_module(module_name)
                provider = plugin_module.DeepSeekModuleProvider()
                self.assertEqual(provider.set_module_version(plugin_module.MODULE_ID, "1.2.3"), "1.2.3")
                self.assertEqual(stored[plugin_module.PLUGIN_ID], {"cli_version": "1.2.3"})
                self.assertEqual(plugin_module.load_cli_version(), "1.2.3")
                fake_modules.list_agents.assert_called_once_with(feature="ai")
                fake_modules.trigger_sync.assert_called_once_with(1)

                fake_modules.trigger_sync.reset_mock()
                self.assertEqual(provider.set_module_version(plugin_module.MODULE_ID, ""), "")
                self.assertEqual(stored[plugin_module.PLUGIN_ID], {"cli_version": ""})
                fake_modules.trigger_sync.assert_called_once_with(1)

                with self.assertRaises(ValueError):
                    provider.set_module_version("ai.unknown", "1.2.3")
                with self.assertRaises(ValueError):
                    provider.set_module_version(plugin_module.MODULE_ID, "bad version!")
        finally:
            if stubbed_base:
                sys.modules.pop(module_name, None)


if __name__ == "__main__":
    unittest.main()
