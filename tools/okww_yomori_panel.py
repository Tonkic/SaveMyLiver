"""Local desktop monitor for the existing OKWW/Yomori runner; not the upstream GUI."""
from __future__ import annotations

import argparse
import codecs
import json
import sys
from pathlib import Path
from uuid import uuid4

from PySide6.QtCore import QProcess, QUrl
from PySide6.QtGui import QDesktopServices
from PySide6.QtWidgets import (
    QApplication,
    QHBoxLayout,
    QLabel,
    QMessageBox,
    QPlainTextEdit,
    QPushButton,
    QVBoxLayout,
    QWidget,
)

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_ENGINE = ROOT / 'third_party/OKWW-DualPC-beta175/workshop-engine'
RUNNER = ROOT / 'tools/okww_yomori_task.py'
RUNS = ROOT / 'runs/services/yomori/okww/panel'
TASKS = {'guide': '指南控制检查', 'daily': '每日活跃', 'garden': '每周游历'}


def worker_args(panel_run, channel_id, engine, task, *, execute):
    args = ['-I', '-B', '-X', 'utf8', str(RUNNER), task, '--channel-id', channel_id, '--engine', str(engine),
            '--evidence-dir', str(panel_run), '--stop-file', str(panel_run / 'STOP')]
    return [*args, '--execute'] if execute else args


def describe_result(report, exit_code):
    if not isinstance(report, dict) or exit_code or report.get('lease_cleanup_error'):
        return '已停止或失败 · 查看日志和证据，勿直接重试'
    outcome = report.get('outcome')
    if outcome == 'observation_only' and report.get('input_attempts') == 0:
        return ('只读通过 · 已识别鸣潮队伍和世界，未发送输入' if report.get('active_team_world')
                else '已读取窗口 · 未识别开放世界，未发送输入')
    if outcome == 'control_verified' and report.get('guide_opened') and report.get('guide_closed'):
        return '控制已验证 · OKWW 打开并关闭了游戏指南'
    if outcome == 'reward_review_required':
        return '积分已达标 · 请在游戏内核对档位奖励'
    return '任务结束 · 未确认目标完成，请查看日志'


class Panel(QWidget):
    def __init__(self, channel_id, engine):
        super().__init__()
        self.channel_id, self.engine = channel_id, engine
        self.process = QProcess(self)
        self.process.setProcessChannelMode(QProcess.ProcessChannelMode.MergedChannels)
        self.process.readyReadStandardOutput.connect(self.read_output)
        self.process.errorOccurred.connect(self.process_error)
        self.process.finished.connect(self.finished)
        self.run_dir = None
        self.closing = False
        self.decoder = codecs.getincrementaldecoder('utf-8')('replace')
        self.log_write_failed = False

        self.setWindowTitle('OKWW–Yomori 控制窗')
        self.resize(770, 470)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(20, 20, 20, 20)
        layout.setSpacing(12)
        target = QLabel(f'鸣潮 · Yomori 通道 {channel_id} · 原生窗口 1920 × 1080')
        target.setStyleSheet('font-size: 17px; font-weight: 600;')
        layout.addWidget(target)
        hint = QLabel('使用本机 OKWW 工坊执行器，不是原版 GUI。每日和每周尚未验收，请勿并行运行其他输入客户端。')
        hint.setWordWrap(True)
        layout.addWidget(hint)
        actions = QHBoxLayout()
        self.start_buttons = []
        for label, task, execute in [('只读检查', 'guide', False), *[(label, task, True) for task, label in TASKS.items()]]:
            button = QPushButton(label)
            button.clicked.connect(lambda checked=False, t=task, e=execute: self.start(t, execute=e))
            self.start_buttons.append(button)
            actions.addWidget(button)
        self.stop_button = QPushButton('停止本轮')
        self.stop_button.clicked.connect(self.stop)
        self.stop_button.setEnabled(False)
        actions.addWidget(self.stop_button)
        layout.addLayout(actions)
        self.status = QLabel('空闲 · 建议先做只读检查，再验证控制。')
        self.status.setWordWrap(True)
        layout.addWidget(self.status)
        self.log = QPlainTextEdit(readOnly=True)
        self.log.document().setMaximumBlockCount(600)
        self.log.setPlaceholderText('任务日志会显示在这里。')
        layout.addWidget(self.log, 1)
        self.evidence_button = QPushButton('打开本轮证据目录')
        self.evidence_button.setEnabled(False)
        self.evidence_button.clicked.connect(self.open_evidence)
        layout.addWidget(self.evidence_button)

    def busy(self):
        return self.process.state() != QProcess.ProcessState.NotRunning

    def set_running(self, running):
        for button in self.start_buttons:
            button.setEnabled(not running)
        self.stop_button.setEnabled(running)
        self.evidence_button.setEnabled(self.run_dir is not None)

    def start(self, task, *, execute, confirm=True):
        if self.busy():
            return
        if execute and confirm:
            message = ('只在已识别的开放世界尝试打开并关闭指南，不战斗、不领奖。' if task == 'guide'
                       else '会运行 OKWW 自带流程并向游戏发送输入。每日可能消耗结晶波片；任务完成后仍需核对奖励。')
            buttons = QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No
            if QMessageBox.question(self, TASKS[task], message, buttons, QMessageBox.StandardButton.No) != (
                QMessageBox.StandardButton.Yes
            ):
                return
        self.run_dir = RUNS / uuid4().hex
        try:
            self.run_dir.mkdir(parents=True)
        except OSError as error:
            self.run_dir = None
            self.status.setText(f'无法创建证据目录：{error}')
            return
        self.set_running(True)
        self.status.setText(f'运行中 · {TASKS[task] if execute else "只读检查"}')
        self.log.clear()
        self.decoder.reset()
        self.log_write_failed = False
        self.process.setWorkingDirectory(str(ROOT))
        self.process.start(str(self.engine / 'runtime/python.exe'),
                           worker_args(self.run_dir, self.channel_id, self.engine, task, execute=execute))

    def open_evidence(self):
        if self.run_dir is not None:
            QDesktopServices.openUrl(QUrl.fromLocalFile(str(self.run_dir)))

    def read_output(self, *, final=False):
        raw = bytes(self.process.readAllStandardOutput())
        text = self.decoder.decode(raw, final=final)
        if raw and self.run_dir is not None and not self.log_write_failed:
            try:
                with (self.run_dir / 'process.log').open('ab') as log:
                    log.write(raw)
            except OSError:
                self.log_write_failed = True
                text = '无法写入本轮 process.log，执行日志仅显示在控制窗。\n' + text
        if text:
            self.log.moveCursor(self.log.textCursor().MoveOperation.End)
            self.log.insertPlainText(text)
            self.log.ensureCursorVisible()

    def stop(self):
        if self.busy() and self.run_dir is not None:
            try:
                (self.run_dir / 'STOP').touch()
            except OSError as error:
                self.status.setText(f'停止标记写入失败：{error}')
                return False
            self.stop_button.setEnabled(False)
            self.status.setText('正在停止 · 等待执行器归还租约')
        return True

    def process_error(self, error):
        if error == QProcess.ProcessError.FailedToStart:
            self.status.setText(f'执行器未启动：{self.process.errorString()}')
            self.set_running(False)

    def finished(self, exit_code, exit_status):
        self.read_output(final=True)
        reports = list(self.run_dir.glob('*/result.json')) if self.run_dir is not None else []
        report = None
        if len(reports) == 1:
            try:
                report = json.loads(reports[0].read_text(encoding='utf-8'))
            except (OSError, ValueError):
                pass
        self.status.setText(describe_result(report, exit_code or exit_status != QProcess.ExitStatus.NormalExit))
        self.set_running(False)
        if self.closing:
            self.close()

    def closeEvent(self, event):
        if self.busy():
            event.ignore()
            self.closing = self.stop()
        else:
            event.accept()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--channel-id', required=True, help='exact authorized Yomori channel ID')
    parser.add_argument('--engine', type=Path, default=DEFAULT_ENGINE)
    args = parser.parse_args()
    engine = args.engine.resolve()
    interpreters = {(engine / 'runtime' / name).resolve() for name in ('python.exe', 'pythonw.exe')}
    if Path(sys.executable).resolve() not in interpreters:
        parser.error('Use runtime/pythonw.exe or runtime/python.exe from the selected OKWW installation')
    if not args.channel_id or args.channel_id != args.channel_id.strip():
        parser.error('Use the exact authorized channel ID')
    app = QApplication([sys.argv[0]])
    panel = Panel(args.channel_id, engine)
    panel.show()
    return app.exec()


if __name__ == '__main__':
    raise SystemExit(main())
