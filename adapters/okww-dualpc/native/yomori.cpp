#include "yomori.hpp"

namespace okww {
namespace {
constexpr auto exe = "Client-Win64-Shipping.exe";
constexpr i64 ms = 1000000;
constexpr int bytes = 1920 * 1080 * 4;
void require(bool ok, const QString &why) { if (!ok) fail("Yomori: " + why); }
bool dimensions(const Json &j) { return j["width"].toInt() == 1920 && j["height"].toInt() == 1080; }
bool validId(const QString &id) { return QRegularExpression("^[0-9a-f]{32}\\z").match(id).hasMatch(); }
bool fresh(qint64 stamp) {
    const auto now = QDateTime::currentMSecsSinceEpoch();
    return stamp <= now && stamp > now - 750;
}
} // namespace

Config Yomori::configure(Config cfg, const QString &data) {
    cfg.json["yomori"] = readJson(data + "/yomori.json");
    cfg.set("capture.source", "yomori");
    cfg.set("capture.recognition_mode", "remote");
    cfg.set("capture.crop", QJsonValue());
    cfg.set("capture.stale_after", 0.75);
    cfg.set("kmbox.protocol", "yomori");
    cfg.set("kmbox.dry_run", false);
    cfg.set("kmbox.target_enabled", false);
    cfg.set("kmbox.position_settle", 0.12);
    cfg.set("kmbox.ui_click_hold", 0.12);
    for (auto key : {"capture.width", "capture.output_width", "kmbox.desktop_width"}) cfg.set(key, 1920);
    for (auto key : {"capture.height", "capture.output_height", "kmbox.desktop_height"}) cfg.set(key, 1080);
    validate(cfg);
    return cfg;
}
void Yomori::validate(const Config &cfg) {
    require(cfg.s("capture.source") == "yomori" && cfg.s("kmbox.protocol") == "yomori" && !cfg.localInput()
        && !cfg.b("kmbox.dry_run") && !cfg.b("kmbox.target_enabled") && cfg.s("yomori.process") == exe
        && cfg.n("yomori.port") > 0 && cfg.n("yomori.port") <= 65535 && !cfg.s("yomori.name").isEmpty()
        && QRegularExpression("^[a-f0-9]{8}\\z").match(cfg.s("yomori.channel")).hasMatch()
        && cfg.n("capture.output_width") == 1920 && cfg.n("capture.output_height") == 1080
        && cfg.n("kmbox.desktop_width") == 1920 && cfg.n("kmbox.desktop_height") == 1080
        && cfg.get("capture.crop").isNull() && cfg.d("capture.stale_after") == 0.75, "设备配置不匹配");
}
Yomori::Yomori(const Config &cfg, std::unique_ptr<YomoriTransport> fake)
    : rpc_(std::move(fake)), channel_(cfg.s("yomori.channel")), name_(cfg.s("yomori.name")),
      port_(cfg.n("yomori.port")), check_(checking()) {
    validate(cfg);
    if (!rpc_) rpc_ = loopback(port_);
    try {
        status(false);
        open(preview_);
        read(preview_);
        worker_ = std::thread(&Yomori::run, this);
    } catch (...) { cleanup(); throw; }
}
Yomori::~Yomori() { shutdown(); }
void Yomori::status(bool control) {
    const auto s = rpc_->call("yomori_status", {{"log_lines",0}});
    const bool access = (s["frameAccess"] == "loopback" && s["tokenRequired"] == false)
        || (s["frameAccess"] == "bearer" && s["tokenRequired"] == true && !qEnvironmentVariableIsEmpty("YOMORI_MCP_TOKEN"));
    require(s["endpoint"] == QString("http://127.0.0.1:%1/mcp/").arg(port_) && access
        && s["frameProtocol"] == "direct_gpu_v1" && s["frameFormats"].toArray().contains("bgra8")
        && s["queue"].toObject()["isRunning"] == false && (!control || s["controlAllowed"] == true), "主控、权限或队列状态不符");
    int count = 0;
    for (auto value : s["channels"].toArray()) {
        const auto c = value.toObject();
        if (c["id"] != channel_) continue;
        ++count;
        require(c["name"] == name_ && c["state"] == "Connected" && c["clientMode"] == "direct_gpu"
            && c["mcpReady"] == true && c["agentOnline"] == true && dimensions(c), "通道未就绪或尺寸变化");
    }
    require(count == 1, "找不到唯一通道");
}
void Yomori::open(Stream &s) {
    const bool control = &s == &control_;
    const auto r = rpc_->call("yomori_frames", {{"action","open"},{"channel_id",channel_},{"scope","window"},
        {"format","bgra8"},{"process_exe",exe},{"for_input",control}});
    const auto id = r["stream"].toString();
    require(validId(id) && id != preview_.id && id != control_.id, "无效的流标识");
    s.id = id;
    const auto luid = r["adapterLuid"].toString(), gen = r["sessionGeneration"].toString();
    require(validId(gen) && luid.toLongLong() != 0 && QString::number(luid.toLongLong()) == luid
        && (generation_.isEmpty() || (generation_ == gen && adapter_ == luid)) && r["channelId"] == channel_
        && r["scope"] == "window" && r["format"] == "bgra8" && r["forInput"] == control && dimensions(r), "窗口协商不匹配");
    generation_ = gen;
    adapter_ = luid;
}
void Yomori::close(Stream &s) {
    if (s.id.isEmpty()) return;
    const auto id = std::exchange(s.id, QString());
    const auto result = rpc_->call("yomori_frames", {{"action","close"},{"stream",id}});
    require(result["stream"] == id && result["closed"] == true, "未确认关闭原帧流");
    ++closes_;
    s.resource.clear();
    s.last = 0;
}
void Yomori::read(Stream &s) {
    const auto began = nowNs();
    const auto f = rpc_->call("yomori_frames", {{"action","acquire"},{"stream",s.id},{"after_seq",s.last},{"timeout_ms",1500}});
    const auto seq = f["sourceSeq"].toInteger(), stamp = f["capturedAtMs"].toInteger();
    const auto resource = f["resource"].toString();
    auto matches = [&](const Json &r) {
        return r["stream"] == s.id && r["channelId"] == channel_ && r["sessionGeneration"] == generation_
            && r["sourceSeq"].toInteger() == seq && r["capturedAtMs"].toInteger() == stamp && fresh(stamp);
    };
    require(matches(f) && dimensions(f) && f["format"] == "bgra8" && seq > lastSource_ && f["slotGeneration"] == s.id
        && f["adapterLuid"] == adapter_ && f["stride"].toInt() == 7680 && f["length"].toInt() == bytes + 16
        && resource.startsWith("Local\\YomoriRead_") && validId(resource.sliced(17))
        && (s.resource.isEmpty() || resource == s.resource), "无效、陈旧或变更的 BGRA 帧");
    auto frame = std::make_shared<Frame>();
    frame->bytes = rpc_->pixels(resource, seq);
    require(frame->bytes.size() == bytes, "BGRA 数据不足");
    const auto r = rpc_->call("yomori_frames", {{"action","release"},{"stream",s.id},{"source_seq",seq}});
    const auto binding = r["windowBinding"].toString();
    const auto auth = r["frameSeq"].toInteger();
    require(matches(r) && !binding.isEmpty() && (s.binding.isEmpty() || s.binding == binding)
        && (&s == &control_ ? auth > s.authorization : auth == seq) && nowNs() - began < 750 * ms, "窗口绑定或帧确认错误");
    s.binding = binding;
    s.authorization = auth;
    s.last = lastSource_ = seq;
    s.resource = resource;
    frame->width = 1920;
    frame->height = 1080;
    frame->stride = 7680;
    frame->sequence = seq;
    frame->format = PixelFormat::BGRA32;
    frame->captured = std::min<i64>(began, nowNs() - (QDateTime::currentMSecsSinceEpoch() - stamp) * ms);
    if (!frames_++) first_ = began;
    latency_.append(double(nowNs() - began) / ms);
    if (latency_.size() > 128) latency_.removeFirst();
    { std::lock_guard lock(display_); frame_ = frame; }
    publish();
}
void Yomori::publish() {
    QJsonArray keys;
    int mods = 0;
    for (int key : keys_) {
        if (key >= 224) mods |= 1 << (key - 224);
        else keys.append(key);
    }
    const bool ok = !closed_ && error_.isEmpty();
    const double fps = frames_ * 1e9 / std::max<i64>(1, nowNs() - first_);
    auto sorted = latency_;
    std::sort(sorted.begin(), sorted.end());
    const Json actual{{"width",1920},{"height",1080},{"backend","Yomori"},{"fourcc","BGRA"},{"measured_fps",fps},
        {"frames",frames_},{"p50_ms",sorted.value(sorted.size()/2)},{"p95_ms",sorted.value(sorted.size()*95/100)}};
    const Json box{{"connected",ok},{"keyboard",ok},{"absolute",true},{"protocol","yomori"},{"dry_run",false},
        {"keys",keys},{"buttons",buttons_},{"modifiers",mods},{"leased",!lease_.isEmpty()}};
    std::lock_guard lock(display_);
    state_ = {{"running",!closed_},{"capture_connected",ok},{"armed",armed_.load()},{"box",box},{"actual",actual},
        {"error",error_},{"simulation",false},{"dry_run",false},{"input_fault",ok ? Json{} : Json{{"reason",error_}}},
        {"input_events",events_},{"renewals",renewals_},{"lease_closes",releases_},{"stream_closes",closes_},
        {"channel",channel_},{"name",name_},{"process",exe},{"adapter",adapter_},{"cleanup_error",cleanupFailed_}};
    if (!ok) frame_.reset();
}
FramePtr Yomori::latest() {
    std::lock_guard lock(display_);
    return frame_ && nowNs() - frame_->captured < 750 * ms ? frame_ : nullptr;
}
Json Yomori::snapshot() {
    std::lock_guard lock(display_);
    auto s = state_;
    const auto age = frame_ ? double(nowNs() - frame_->captured) / ms : -1.;
    s["age_ms"] = age;
    if (age < 0 || age >= 750) s["capture_connected"] = false;
    return s;
}

void Yomori::input(QString action, Json args) {
    const bool ending = action == "close" || action.endsWith("_up");
    const auto start = nowNs();
    if (!ending) {
        require(!quit_ && latest() && control_.last == lastSource_ && !control_.binding.isEmpty(), "缺少新鲜授权帧");
        require(action == "acquire" || (!lease_.isEmpty() && start < expires_), "租约已失效");
        args["window_binding"] = control_.binding;
        args["frame_seq"] = control_.authorization;
    }
    args["action"] = action;
    args["channel_id"] = channel_;
    args["session_generation"] = generation_;
    if (!lease_.isEmpty()) args["lease_id"] = lease_;
    if (action != "acquire" && action != "renew" && action != "close") ++events_;
    const auto r = rpc_->call("yomori_window_input", args);
    require(r["action"] == action && r["channelId"] == channel_ && r["sessionGeneration"] == generation_, "输入回执不符");
    if (action == "acquire") {
        lease_ = r["leaseId"].toString();
        require(!lease_.isEmpty(), "缺少租约标识");
    }
    if (action == "renew" || action == "acquire") {
        const int ttl = r["leaseMs"].toInt();
        require(ttl > 0 && ttl <= 5000 && nowNs() < start + ms * ttl, "租期无效");
        expires_ = start + ms * ttl;
        if (action == "renew") ++renewals_;
    }
}
void Yomori::acquire() {
    status(true);
    open(control_);
    // The two streams have different tokens. Re-check the original preview slot
    // after gpu_info, before letting the new control slot authorize an action.
    read(preview_);
    read(control_);
    input("acquire");
    point_ = {960,540};
    close(preview_);
}
void Yomori::release() {
    if (lease_.isEmpty()) return;
    try { input("close"); }
    catch (...) { cleanupFailed_ = true; lease_.clear(); throw; }
    lease_.clear();
    keys_.clear();
    buttons_ = 0;
    ++releases_;
}
void Yomori::cleanup() {
    armed_ = false;
    try { release(); } catch (...) { cleanupFailed_ = true; }
    for (auto stream : {&control_, &preview_}) {
        try { close(*stream); } catch (...) { cleanupFailed_ = true; }
    }
    if (cleanupFailed_) error_ += " 原租约或帧流清理未确认。";
}
void Yomori::fault(QString reason) {
    error_ = reason;
    quit_ = true;
    cleanup();
    publish();
}
QString Yomori::shutdown() {
    quit_ = true;
    if (worker_.joinable()) worker_.join();
    std::lock_guard lock(io_);
    if (!closed_) { closed_ = true; cleanup(); publish(); }
    return error_;
}
void Yomori::run() {
    while (!quit_) {
        std::this_thread::sleep_for(std::chrono::milliseconds(3));
        std::lock_guard lock(io_);
        if (quit_) break;
        try {
            read(armed_ ? control_ : preview_);
            if (armed_) {
                require(nowNs() - pulse_ < 1500 * ms, "任务心跳超时");
                if (!lease_.isEmpty() && expires_ - nowNs() < 2500 * ms) input("renew");
            }
        } catch (const std::exception &e) { fault(errorText(e)); }
    }
}
Json Yomori::verify() {
    std::lock_guard lock(io_);
    require(check_ && !quit_ && !armed_ && !events_ && !releases_, "仅限一次空租约自检");
    try {
        acquire();
        read(control_);
        input("renew");
        release();
        close(control_);
        open(preview_);
        read(preview_);
        return snapshot();
    } catch (const std::exception &e) { fault(errorText(e)); throw; }
}
void Yomori::arm(bool on) {
    std::lock_guard lock(io_);
    if (on == armed_) return;
    try {
        if (on) {
            require(!check_ && !quit_, "自检或故障期间禁止输入");
            acquire();
            pulse_ = nowNs();
            armed_ = true;
        } else {
            armed_ = false;
            release();
            close(control_);
            open(preview_);
            read(preview_);
        }
        publish();
    } catch (const std::exception &e) { fault(errorText(e)); throw; }
}
bool Yomori::heartbeat() {
    if (!armed_ || quit_ || nowNs() - pulse_ >= 1500 * ms) return false;
    pulse_ = nowNs();
    return true;
}
Json Yomori::command(const Json &q) {
    const auto op = q["op"].toString();
    if (op == "heartbeat") heartbeat();
    if (op == "state" || op == "probe" || op == "connect" || op == "heartbeat") return snapshot();
    std::lock_guard lock(io_);
    try {
        if (op == "release") { release(); publish(); return {}; }
        require(!check_ && !quit_ && armed_ && nowNs() - pulse_ < 1500 * ms, "未武装或心跳已失效");
        if (lease_.isEmpty()) { read(control_); input("acquire"); }
        require(nowNs() - pulse_ < 1500 * ms, "输入前心跳过期");
        send(q);
        publish();
        return snapshot()["box"].toObject();
    } catch (const std::exception &e) { fault(errorText(e)); throw; }
}
#include "yomori_actions.inc"
} // namespace okww
