if (Yomori::checking() && previewFrame_ && isVisible() && !isMinimized() && floatingPreview_
    && floatingPreview_->isVisible() && !floating_->isMinimized() && !closing_) {
    const int count = property("yomoriRendered").toInt() + 1;
    setProperty("yomoriRendered", count);
    if (count == 30 && !property("yomoriStarted").toBool()) {
        setProperty("yomoriStarted",true);
        log("已显示 30 帧，正在验证独占租约（零键鼠事件）…");
        runAsync([this] { return backend_.verifyYomori(); }, [this](auto result) {
            setProperty("yomoriVerified",true);
            log(QString("空租约验证完成：续约 %1 次，关闭 %2 次，发送键鼠 %3 次。已恢复只读预览。")
                .arg(result["renewals"].toInt()).arg(result["lease_closes"].toInt()).arg(result["input_events"].toInt()));
        });
    }
    if ((count == 90 || count == 300) && property("yomoriVerified").toBool()) {
        auto receipt = backend_.snapshot();
        receipt["rendered"] = count;
        receipt["timestamp"] = QDateTime::currentDateTime().toString(Qt::ISODateWithMs);
        receipt["engine_ready"] = engineReady_;
        receipt["automation"] = automation_;
        receipt["recognition_monitor"] = previewRecognition_;
        receipt["preview_width"] = image.width();
        receipt["preview_height"] = image.height();
        receipt["pid"] = QCoreApplication::applicationPid();
        int lo = 255, hi = 0;
        for (int y = 0; y < image.height(); y += 9)
            for (int x = 0; x < image.width(); x += 9) {
                const int gray = qGray(image.pixel(x,y));
                lo = std::min(lo,gray); hi = std::max(hi,gray);
            }
        receipt["luma_range"] = hi - lo;
        try { writeJson(data_ + QString("/yomori-check-%1.json").arg(count), receipt); }
        catch (const std::exception &e) { log(errorText(e)); }
    }
}
