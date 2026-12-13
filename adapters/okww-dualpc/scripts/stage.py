"""Export the pinned Git tree, inject reviewed native hooks and guard incremental staging."""
import hashlib
import json
import subprocess
import tempfile
import zipfile
from pathlib import Path

ADAPTER = Path(__file__).resolve().parents[1]
ROOT = ADAPTER.parents[1]
UPSTREAM = ROOT / 'third_party/OKWW-DualPC-upstream'
OUT = ROOT / 'runs/builds/okww-yomori'
PIN = json.loads((ADAPTER / 'manifest.json').read_text())


def git(*args):
    return subprocess.check_output(['git', '-C', UPSTREAM, *args], text=True).strip()


def patch(native):
    def edit(path, before, after, count=1):
        file = native / path
        text = file.read_text(encoding='utf-8')
        if text.count(before) != count:
            raise ValueError(f'Unexpected {file.name}: {before}')
        file.write_text(text.replace(before, after), encoding='utf-8', newline='\n')

    def hook(path, anchor, body):
        edit(path, anchor, anchor + '\n    ' + body)

    for folder in ('native', 'ui', 'tests'):
        for item in (ADAPTER / folder).glob('yomori*'):
            dest = native / 'platform' / item.name
            if dest.exists():
                raise ValueError(dest)
            dest.write_bytes(item.read_bytes())
    cmake = native / 'CMakeLists.txt'
    with cmake.open('a', encoding='utf-8') as output:
        output.write('\ninclude(platform/yomori.cmake)\n')
    for path in ('platform/backend.hpp', 'platform/common.cpp', 'ui/window.cpp'):
        edit(path, '#include "common.hpp"' if path.endswith('common.cpp') else (
            '#include "controller.hpp"' if path.endswith('hpp') else '#include "window.hpp"'),
            ('#include "common.hpp"' if path.endswith('common.cpp') else (
                '#include "controller.hpp"' if path.endswith('hpp') else '#include "window.hpp"'))
            + '\n#include "yomori.hpp"')
    for method in ('validateBox', 'validateCapture'):
        hook('platform/common.cpp', f'void Config::{method}() const {{',
             'if (s("capture.source") == "yomori") return Yomori::validate(*this);')
    hook('platform/backend.hpp', 'class Backend {', 'std::unique_ptr<Yomori> yomori_;')
    backend = 'platform/backend.cpp'
    hook('platform/backend.hpp', 'explicit Backend(bool compatibilityChannel = true);',
         'Json verifyYomori() { std::lock_guard lock(mutex_); if (!yomori_) fail("未连接"); return yomori_->verify(); }')
    hook(backend, 'void Backend::start(const Config &cfg, bool simulation) {\n    std::lock_guard lock(mutex_);',
         '''stop();
    if (!simulation) {
        Yomori::validate(cfg);
        cfg_ = cfg;
        simulation_ = false;
        error_.clear();
        inputFault_ = {};
        yomori_ = std::make_unique<Yomori>(cfg);
        running_ = true;
        return;
    }''')
    hook(backend, 'void Backend::stop() {\n    std::lock_guard lock(mutex_);',
         '''if (yomori_) {
        running_ = false;
        error_ = yomori_->shutdown();
        yomori_.reset();
        if (!error_.isEmpty()) qWarning().noquote() << error_;
        return;
    }''')
    hook(backend, 'FramePtr Backend::frameLocked() {', 'if (yomori_) return yomori_->latest();')
    for method, body in {
        'arm(bool enabled)': 'return yomori_->arm(enabled);',
        'heartbeat()': 'return yomori_->heartbeat();',
        'tryRecoverTaskHeartbeat()': 'return false;',
        'physicalKeyDown(int vk)': 'return false;', 'physicalHotkey(int vk)': 'return false;',
        'testMove()': 'fail("Yomori 禁止设备移动测试");',
        'snapshot()': 'return yomori_->snapshot();',
        'dispatch(const QJsonObject &q)': 'fail("Yomori 不允许兼容通道输入");',
    }.items():
        hook(backend, 'Backend::' + method + ' {\n    std::lock_guard lock(mutex_);', 'if (yomori_) ' + body)
    hook(backend, 'QJsonObject Backend::nativeCommand(QJsonObject command) {',
         'std::lock_guard lock(mutex_);\n    if (yomori_) return yomori_->command(command);')
    hook('host/runtime/main.cpp', 'parser.addHelpOption();',
         'parser.addOption({"yomori-check", "Visible connection check, no task or input"});')
    edit('host/runtime/main.cpp', 'if (!parser.isSet("run-task") && !parser.isSet("smoke") && requestAdministratorLaunch())\n        return 0;',
         '''if (parser.isSet("run-task") || parser.isSet("smoke") || parser.isSet("data") || parser.isSet("root")) return 2;
    app.setProperty("yomoriCheck", parser.isSet("yomori-check"));''')
    edit('host/runtime/main.cpp', 'request["op"] == "run"', 'false /* no scheduled input */')
    ui = 'ui/window.cpp'
    edit(ui, 'setWindowTitle(product::title);', 'setWindowTitle(product::title + QString(" · Yomori 本地测试版"));', 2)
    edit(ui, 'RegisterHotKey(reinterpret_cast<HWND>(winId()), 1, MOD_NOREPEAT, VK_F9);',
         '#include "yomori_start.inc"')
    edit(ui, 'diagnostics->setExpanded(false);', 'diagnostics->setExpanded(true);')
    edit(ui, '右上角“开始”连接设备并运行实时任务；“停止”释放设备。F9 仅暂停或继续自动任务。',
         'Yomori · 仅连接预览不占用输入。手动启动任务后独占窗口；暂停或停止释放租约。')
    hook(ui, 'captureSource_->setObjectName("captureSource");', 'captureSource_->addItem("Yomori · Direct GPU / BGRA", "yomori");')
    edit(ui, 'captureSource_->setCurrentIndex(std::max(0, captureSource_->findData(source)));',
         'captureSource_->setCurrentIndex(0);\n    captureSource_->setEnabled(false);')
    edit(ui, 'protocol_->setCurrentIndex(std::max(0, protocol_->findData(deviceDraftConfig_.s("kmbox.protocol"))));',
         'protocol_->addItem("Yomori 窗口独占租约", "yomori");\n    protocol_->setCurrentIndex(2);')
    edit(ui, '    scanDesktopTargets();\n    deviceAutoSaveReady_ = true;',
         '    #include "yomori_settings.inc"\n    deviceAutoSaveReady_ = true;')
    hook(ui, 'Config Window::deviceConfiguration(bool requireSelection) const {',
         'if (captureSource_->currentData() == "yomori") return Yomori::configure(deviceDraftConfig_, data_);')
    hook(ui, 'void Window::startTask(QString id, bool exitAfter, double limitSeconds, bool automatic) {',
         'if (automatic || Yomori::checking()) { log("自检或自动重试期间禁止启动任务。"); return; }')
    edit(ui, 'QString captureConnectionLabel = "已连接";', 'QString captureConnectionLabel = "Yomori";')
    hook(ui, 'const bool running = s["running"].toBool(), captured = s["capture_connected"].toBool();',
         'if (s["actual"].toObject()["backend"] == "Yomori") setWindowTitle(product::title + QString(" · Yomori · ") + (s["armed"].toBool() ? "独占控制" : "只读预览"));')
    edit(ui, ': box["connected"].toBool() ? "已连接"', ': box["connected"].toBool() ? (s["armed"].toBool() ? "独占控制" : "未占用 · 只读")')
    hook('ui/classic_preview.cpp', 'preview_->setImage(image);', '#include "yomori_preview.inc"')
    for method in ('checkAppUpdates(bool manual)', 'showAppUpdates()', 'prepareAppUpdate(const update::Release &release, QDialog *dialog)'):
        hook('ui/classic_update.cpp', 'void Window::' + method + ' {',
             ('if (manual) ' if 'manual' in method else '') + 'log("Yomori 测试版请单独构建更新。");\n    return;')


def main():
    if (git('rev-parse', 'HEAD') != PIN['commit'] or git('status', '--porcelain')
            or git('rev-parse', PIN['tag'] + '^{}') != PIN['commit']):
        raise ValueError('Expected clean pinned checkout')
    OUT.mkdir(parents=True, exist_ok=True)
    stage = OUT / 'source'
    receipt = OUT / 'source-hashes.json'
    with tempfile.TemporaryDirectory(dir=OUT) as temp:
        folder = Path(temp) / 'tree'
        archive = Path(temp) / 'upstream.zip'
        git('archive', '--format=zip', '-o', str(archive), PIN['commit'])
        with zipfile.ZipFile(archive) as files:
            files.extractall(folder)
        patch(folder / 'native')
        old = json.loads(receipt.read_text()) if stage.exists() else {}
        if stage.exists():
            for f in stage.rglob('*'):
                if f.is_symlink() or f.is_junction():
                    raise ValueError(f'Unsafe staging path: {f}')
                if (f.is_file() and '__pycache__' not in f.parts
                        and hashlib.sha256(f.read_bytes()).hexdigest() != old.get(f.relative_to(stage).as_posix())):
                    raise ValueError(f'Unmanaged staging change: {f}')
        hashes = {}
        for f in folder.rglob('*'):
            if f.is_file():
                name = f.relative_to(folder).as_posix()
                hashes[name] = hashlib.sha256(f.read_bytes()).hexdigest()
        if old.keys() - hashes.keys():
            raise ValueError('Use a fresh build tree for removed sources')
        for name, digest in hashes.items():
            target = stage / name
            if old.get(name) != digest or not target.exists():
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes((folder / name).read_bytes())
        receipt.write_text(json.dumps(hashes, indent=2))
        print('Staged', len(hashes), 'files at', PIN['commit'])


if __name__ == '__main__':
    main()
