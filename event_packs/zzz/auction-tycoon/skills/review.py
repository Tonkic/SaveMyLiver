"""Read-only entrypoint until cross-account auction execution is validated."""


def review_public_lobby(ctx):
    ctx.handoff("识别到大众场候选；请复核免费入场和当前任务，再决定是否匹配。未发送输入。")
