#pragma once
#include "common.hpp"

namespace okww {
using Json = QJsonObject;
struct YomoriTransport {
    virtual ~YomoriTransport() = default;
    virtual Json call(QString tool, Json args) = 0;
    virtual QByteArray pixels(QString resource, qint64 seq) = 0;
};
std::unique_ptr<YomoriTransport> loopback(int port);

class Yomori final {
    struct Stream {
        QString id, resource, binding;
        qint64 last = 0, authorization = 0;
    } preview_, control_;
    std::unique_ptr<YomoriTransport> rpc_;
    QString channel_, name_, generation_, adapter_, lease_, error_;
    int port_;
    bool check_, closed_ = false, cleanupFailed_ = false;
    qint64 lastSource_ = 0, expires_ = 0, first_ = 0;
    std::atomic<i64> pulse_{0};
    std::atomic<bool> quit_{false}, armed_{false};
    std::mutex io_, display_;
    FramePtr frame_;
    Json state_;
    std::thread worker_;
    QSet<int> keys_;
    int buttons_ = 0, events_ = 0, frames_ = 0, renewals_ = 0, releases_ = 0, closes_ = 0;
    QPoint point_{960, 540};
    QList<double> latency_;
    void status(bool control);
    void open(Stream &stream);
    void close(Stream &stream);
    void read(Stream &stream);
    void publish();
    void input(QString action, Json params = {});
    void acquire();
    void release();
    void fault(QString reason);
    void cleanup();
    void run();
    void send(const Json &q);
  public:
    explicit Yomori(const Config &, std::unique_ptr<YomoriTransport> fake = {});
    ~Yomori();
    static Config configure(Config cfg, const QString &data);
    static void validate(const Config &cfg);
    static bool checking() { return QCoreApplication::instance()->property("yomoriCheck").toBool(); }
    FramePtr latest();
    Json snapshot();
    Json verify();
    void arm(bool on);
    bool heartbeat();
    Json command(const Json &q);
    QString shutdown();
};
} // namespace okww
