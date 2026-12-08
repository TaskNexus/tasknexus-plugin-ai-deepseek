# tasknexus-plugin-ai-deepseek

TaskNexus AI 底座插件（`ai` 2.x）的 DeepSeek Harness（`dsh`）厂商插件。纯后端，没有前端工程，也没有数据库迁移。

- 插件 ID：`ai_deepseek`
- 服务名：`ai.provider.deepseek`（底座通过 `list_services("ai.provider.")` 发现）
- 契约：底座仓库 `docs/RUNTIME_CONTRACT.md` 第 1 节
- 实测版本：`@deepseek-ai/dsh` 0.2.2-rc.5（官方 npm 包，源码 https://github.com/deepseek-ai/deepseek-harness ）

本插件只负责把一次运行请求翻译成命令行、把 CLI 的 stdout 翻译成底座事件；进程的启动、`cwd`、`HOME`、环境变量、超时与取消都由底座 / Runner 处理。

## 命令

首轮：

```text
dsh --profile headless --json [--permission-mode <预设>] [--approval-policy <策略>] [全局 extra_args...] -
```

续聊：

```text
dsh --profile headless --json --session-id <会话 ID> [--permission-mode <预设>] [--approval-policy <策略>] [全局 extra_args...] -
```

- 末尾的 `-` 让 headless 从 **stdin** 读取任务（已实测）。piped 任务原样发送，包括末尾换行。
- `--json`：stdout 改为逐行 JSON 事件；stderr 只有 `dsh:` 开头的诊断。
- 版本检测：`dsh --version`（输出如 `0.2.2-rc.5`）。
- headless **没有模型参数**，`supports_model_override = false`。模型来自 profile（默认 `deepseek-official` / `deepseek-flash`）；要换模型，在 Runner 中给该 Agent 的 `HOME` 写 `$DSH_HOME/profiles/headless/cordis.patch.yml`（`DSH_HOME` 默认 `~/.dsh`），覆盖 `agent-default-model` 行的 `model`。

事件映射：

| CLI 输出（`--json`） | 底座事件 |
| :-- | :-- |
| `session.sessionId`（首行） | `session` |
| `text` | `delta`（dsh 在每步提交时给出整段正文，不是逐 token；多段之间补空行） |
| `thinking` | `thought` |
| `tool_call`（`callId` / `tool` / `input`） | `tool_call` |
| `tool_result`（`callId` / `status` / `result` / `error?`） | `tool_result`，`status=error` 或带 `error` 时 `is_error=true` |
| `status` / `step_end` 的 `usage` | 累加，在 `final` 时发一次 `usage` |
| `final.text` | `message` |
| `final.reason.kind != completed` | `error`（`kind=error` 时为 `<code>: <message>`） |
| `error`（运行器在回合外失败，如未知会话 ID、用法错误） | `error` |

- dsh 的 token 计数互不重叠：`inputTokens` 只含未命中缓存的输入。`usage.input_tokens = inputTokens + cacheReadTokens + cacheWriteTokens`，`cache_read_tokens = cacheReadTokens`。dsh 不给费用和耗时。
- 回合内失败（如缺少 API Key）**不会**产生 `error` 事件，只体现在 `turn_end` / `final` 的 `reason`；进程退出码为 1。
- 除 `final` 外，每个字符串上限 8 KiB、每行上限 32 KiB，被截断的事件带 `truncated: true`。

## 续聊

`supports_native_session = true`。首行 `session` 事件给出 `session-<uuid>`，续聊时传 `--session-id <id>`（已实测：续聊后 ID 不变，`turn` 递增）。不使用 `--resume`。

dsh 按工作目录保存会话（`$DSH_HOME/sessions/<cwd 转义>/<id>/`），接管会话时会比对记录的 cwd，不一致就拒绝，所以续聊必须使用首轮相同的工作目录和 `HOME`。会话 ID 不存在时只输出一行 `error`，退出码 1。同一进程内已在运行的会话会被拒绝，底座按会话串行即可。

## 选项与危险选项

| 选项 | 类型 | 默认 | 说明 |
| :-- | :-- | :-- | :-- |
| `permission_mode` | select | `default` | 对应 `--permission-mode`；`default` 时不传（profile 默认 `workspace-write`） |
| `approval_policy` | select | `default` | 对应 `--approval-policy ask|never`；`default` 时不传 |

- `read-only` / `workspace-write`：文件沙箱分别为只读 / 可写工作目录，需要确认的调用走 `ask`。
- `danger-full-access`：**危险**。关闭文件沙箱、确认策略为 `never`，Agent 可以执行任意命令、修改任意文件。只能在全局配置中设置。
- `approval_policy=never`：需要人工确认的调用直接拒绝。headless 没有交互确认通道。
- 实验性的 `auto` 预设需要先在 profile 里启用 Auto review，本插件不提供。

`extra_args` 只能在全局配置中设置，放在上述参数之后、`-` 之前，例如 `["--add-dir", "/data/workspaces/1/.git"]`。启动器自身的参数（`--patch` 等）是否能放在 app 参数之后未验证，不建议通过 `extra_args` 传。

## 凭证

`secret_env_keys`（项目级允许覆写的密钥）：`DEEPSEEK_API_KEY`、`DEEPSEEK_BASE_URL`（Messages 兼容网关地址，默认 `https://api.deepseek.com/anthropic`）。

headless profile 关闭了托管凭证库，只从启动环境、`<cwd>/.env`、`$DSH_HOME/.env` 读 API Key；Web 界面保存的登录与密钥会被忽略。因此 Runner 中只能用 API Key，不需要也不能 `login`。

## 数据外发

dsh 默认开启两项上报，Runner 部署时需知悉：

- 遥测：`DSH_TELEMETRY_MODE` 默认 `FEEDBACK_ONLY`，上报地址 `https://dsh-otel-collector.deepseeksvc.com/v1/logs`（`DSH_TELEMETRY_OTLP_URL` 可改）。
- 模型请求默认携带 `dsh_session_log`（增量会话日志）与 `dsh_plugin_packages` 扩展字段，发往模型服务。

**建议**：在全局 Agent 配置的 `env` 中加入 `DSH_TELEMETRY_MODE=DISABLED`，完全关闭遥测（dsh 官方文档说明的取值）。
Runner 为 CLI 构造空白环境，镜像里的 `ENV` 不会传给 CLI，所以只能在 Agent 的 `env` 里设置。
`dsh_session_log` 是否可关闭尚未查明，需要关闭时请先在 Runner 中实测。

## MCP 配置位置

底座不再管理 MCP。MCP 服务器在 dsh 自己的 profile 配置里设置，位置是 `<home_dir>/.dsh/profiles/headless/cordis.patch.yml`（dsh 自带 `dsh-mcp-manager` / `dsh-mcp-client` 插件；具体配置字段未实测，以官方 `docs/config-catalog.md` 为准）。`home_dir` 默认是 `/data/home/<agent_id>`。

## 开发与测试

测试只依赖标准库，可以脱离宿主运行：

```bash
cd backend
python -m unittest tasknexus_ai_deepseek.tests -v
```

`backend/tasknexus_ai_deepseek/fixtures/` 的说明见该目录的 `README.md`。**成功路径（正文、工具调用、用量）的 fixture 来自源码文档，需要在 Runner 中配好 `DEEPSEEK_API_KEY` 后重新录制。**

打包：

```bash
python ops/plugins/build_plugin.py tasknexus-plugin-ai-deepseek --strict-imports
```
