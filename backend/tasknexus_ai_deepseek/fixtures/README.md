# DeepSeek Harness（dsh）录制说明

## 真实录制（@deepseek-ai/dsh 0.2.2-rc.5）

在临时容器（`node:22-bookworm`，`npm install -g @deepseek-ai/dsh@0.2.2-rc.5`）中以 uid 10001、`HOME=/data/home/deepseek-main`、cwd `/data/workspaces/1`、空白环境（`PATH`/`HOME`/`USER`/`LOGNAME`/`LANG=C.UTF-8`/`TERM=dumb`/`NO_COLOR=1`）录制，prompt 走 stdin。没有 `DEEPSEEK_API_KEY`，所以只得到失败路径。

| 文件 | 命令 | stdin | 退出码 |
| :-- | :-- | :-- | :-- |
| `first_turn_no_key.jsonl` | `dsh --profile headless --json -` | `say hi` | 1 |
| `resume_no_key.jsonl` | `dsh --profile headless --json --session-id session-80410a18-1c36-4a6c-91af-e72162bad7c9 -` | `continue` | 1 |
| `resume_unknown_id.jsonl` | `dsh --profile headless --json --session-id session-does-not-exist -` | `x` | 1 |

对应的 `*.stderr.txt` 是同一次运行的 stderr；`help.txt` / `help-headless.txt` 是 `dsh --help` 与 `dsh --profile headless --help` 的原样输出。

由此确认：

- 首行 `{"type":"session","sessionId":...}` 是会话 ID；按 ID 续聊后 `sessionId` 不变，`turn` 从 2 开始，说明会话已按 ID 持久化并被接管。
- 未知 ID 时只输出一行 `{"type":"error",...}`，没有 `final`。
- 缺少密钥时没有 `error` 事件：失败写在 `turn_end` / `final` 的 `reason.kind=error`，`reason.error.code=MISSING_CREDENTIAL`。

这些文件不含密钥、邮箱或账户 ID（会话 ID 是随机生成的）。

## 来自文档，需在 Runner 中重新录制

`doc_tool_call.jsonl` **不是真实输出**。它按 dsh-headless 的 `src/json-stream.ts`（事件 `session` / `status` / `thinking` / `text` / `tool_call` / `tool_result` / `final`，`step_end` 带 `usage`）和包 README 手写，工具名 `list_dir` 与数值是示意。Runner 配好 `DEEPSEEK_API_KEY` 后，应以「列出当前目录文件」类 prompt 重新录制成功路径（首轮、续聊、工具调用）并替换。
