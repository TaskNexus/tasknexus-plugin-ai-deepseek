from plugin_system.base import TaskNexusPlugin

from .provider import SERVICE_NAME, DeepSeekProvider

PLUGIN_ID = "ai_deepseek"


class AiDeepSeekPlugin(TaskNexusPlugin):
    plugin_id = PLUGIN_ID
    name = "AI Agent：DeepSeek（dsh）"
    version = "1.0.0"
    description = "为 AI 底座插件提供 DeepSeek Harness（dsh）适配：命令构造、headless JSON 事件解析与原生续聊。"

    def get_services(self) -> dict:
        return {SERVICE_NAME: DeepSeekProvider()}
