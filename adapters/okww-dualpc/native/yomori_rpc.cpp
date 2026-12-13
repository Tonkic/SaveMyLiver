#include "yomori.hpp"
#include <winhttp.h>

namespace okww {
namespace {
using Http = std::unique_ptr<void, decltype(&WinHttpCloseHandle)>;
class Loopback final : public YomoriTransport {
    Http session_{WinHttpOpen(L"OKWW-Yomori/1", WINHTTP_ACCESS_TYPE_NO_PROXY,
                              WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0), WinHttpCloseHandle};
    Http server_{nullptr, WinHttpCloseHandle};
    int id_ = 0;
  public:
    explicit Loopback(int port) {
        if (!session_ || !WinHttpSetTimeouts(session_.get(), 500, 700, 1200, 3000)) fail("Yomori HTTP 初始化失败");
        server_.reset(WinHttpConnect(session_.get(), L"127.0.0.1", INTERNET_PORT(port), 0));
        if (!server_) fail("Yomori 本机连接失败");
    }
    Json call(QString tool, Json args) override {
        const auto label = tool + "/" + args["action"].toString();
        if (tool == "yomori_status") args.remove("action");
        auto body = QJsonDocument(Json{{"jsonrpc","2.0"},{"id",++id_},{"method","tools/call"},
            {"params", Json{{"name",tool},{"arguments",args}}}}).toJson(QJsonDocument::Compact);
        Http request(WinHttpOpenRequest(server_.get(), L"POST", L"/mcp/", nullptr, nullptr, nullptr, 0), WinHttpCloseHandle);
        DWORD disabled = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES;
        if (!request || !WinHttpSetOption(request.get(), WINHTTP_OPTION_DISABLE_FEATURE, &disabled, sizeof disabled))
            fail("无法关闭 HTTP 重定向");
        QString headers = "Content-Type: application/json\r\n";
        const auto token = qEnvironmentVariable("YOMORI_MCP_TOKEN").trimmed();
        if (token.contains('\r') || token.contains('\n')) fail("无效认证头");
        if (!token.isEmpty()) headers += "Authorization: Bearer " + token + "\r\n";
        DWORD code = 0, size = sizeof code;
        if (!WinHttpSendRequest(request.get(), headers.toStdWString().c_str(), DWORD(-1), body.data(),
                                DWORD(body.size()), DWORD(body.size()), 0) || !WinHttpReceiveResponse(request.get(), nullptr)
            || !WinHttpQueryHeaders(request.get(), WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                                    nullptr, &code, &size, nullptr) || code != 200)
            fail(label + " 本机请求失败，不重发");
        QByteArray response;
        char buf[8192];
        DWORD n = 0;
        do {
            if (!WinHttpReadData(request.get(), buf, sizeof buf, &n) || response.size() + n > 262144)
                fail(label + " 回执读取失败");
            response.append(buf, n);
        } while (n);
        const auto reply = QJsonDocument::fromJson(response).object();
        const auto result = reply["result"].toObject();
        if (reply["jsonrpc"] != "2.0" || reply["id"].toInteger() != id_ || reply.contains("error")
            || result["isError"].toBool() || !result["structuredContent"].isObject())
            fail(label + " 请求被拒绝或回执不匹配");
        return result["structuredContent"].toObject();
    }
    QByteArray pixels(QString resource, qint64 seq) override {
        constexpr int length = 1920 * 1080 * 4;
        auto mapping = OpenFileMappingW(FILE_MAP_READ, FALSE, resource.toStdWString().c_str());
        if (!mapping) fail("BGRA 映射不可读");
        auto handleGuard = qScopeGuard([&] { CloseHandle(mapping); });
        auto view = static_cast<const char *>(MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, length + 16));
        if (!view) fail("BGRA 映射长度错误");
        auto viewGuard = qScopeGuard([&] { UnmapViewOfFile(view); });
        auto stamp = [&](int offset) { return *reinterpret_cast<const volatile qint64 *>(view + offset); };
        if (stamp(0) != seq) fail("BGRA 帧未就绪");
        MemoryBarrier();
        QByteArray copy(view + 8, length);
        MemoryBarrier();
        if (stamp(8 + length) != seq || stamp(0) != seq) fail("BGRA 复制时源帧已改变");
        return copy;
    }
};
} // namespace
std::unique_ptr<YomoriTransport> loopback(int port) { return std::make_unique<Loopback>(port); }
} // namespace okww
