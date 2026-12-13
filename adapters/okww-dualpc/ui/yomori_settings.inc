// This distribution is deliberately single-transport. Keep the upstream widgets
// alive for profile serialization, but never scan desktop targets or a KMBox.
captureForms_->hide();
expandCapture->hide();
captureAdvanced->hide();
overlayHint->hide();
protocol_->setEnabled(false);
boxForms_->hide();
expand->hide();
moveTest->hide();
moveHint->setText("预览不占用键鼠。输入只发送到同一副会话的鸣潮窗口，连接异常时停止。");
const auto targetInfo = readJson(data_ + "/yomori.json");
auto targetLabel = new QLabel(QString("%1 · %2 · 127.0.0.1:%3\n%4 · 1920 × 1080")
    .arg(targetInfo["name"].toString(), targetInfo["channel"].toString())
    .arg(targetInfo["port"].toInt()).arg(targetInfo["process"].toString()));
targetLabel->setTextFormat(Qt::PlainText);
captureLayout->addWidget(targetLabel);
if (Yomori::checking()) pageNote->setText("Yomori 连接自检 · 显示画面后验证空租约，不发送键鼠。自检模式不能启动任务。");
