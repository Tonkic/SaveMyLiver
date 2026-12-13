QTimer::singleShot(600, this, [this] {
    if (!isVisible() || isMinimized() || closing_) return;
    if (auto show = findChild<QPushButton *>("previewToggle")) show->setChecked(true);
    if (auto monitor = findChild<QCheckBox *>("previewRecognitionToggle")) monitor->setChecked(true);
    if (auto floating = findChild<QPushButton *>("floatingPreviewToggle")) floating->click();
    if (Yomori::checking()) {
        log("Yomori 自检：只读预览 → 空租约申请、续约和关闭 → 只读预览。不会启动任务或发送键鼠。");
        connectDevices();
    }
});
