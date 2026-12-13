#include "yomori.hpp"
#include <QtTest>
using namespace okww;
namespace {
const QString channel = "abcd1234", gen(32,'d');
struct Fake final : YomoriTransport {
    QString fault;
    int opens = 0;
    qint64 seq = 1000, stamp = 0;
    QString control;
    QStringList actions;
    QByteArray pixels(QString, qint64) override { return QByteArray(1920*1080*4, char(128)); }
    Json call(QString tool, Json a) override {
        const auto action = a["action"].toString();
        if (tool == "yomori_status") {
            Json c{{"id",channel},{"name","fixture"},{"state","Connected"},{"clientMode","direct_gpu"},
                   {"agentOnline",true},{"mcpReady",true},{"width",1920},{"height",1080}};
            return {{"endpoint","http://127.0.0.1:23100/mcp/"},{"frameAccess","loopback"},{"tokenRequired",false},
                    {"frameFormats",QJsonArray{"bgra8"}},{"frameProtocol","direct_gpu_v1"},{"controlAllowed",true},
                    {"queue",Json{{"isRunning",fault == "busy"}}},{"channels",QJsonArray{c}}};
        }
        Json r{{"channelId",channel},{"sessionGeneration",gen}};
        if (tool == "yomori_window_input") {
            actions.append(action);
            if (a["channel_id"] != channel || a["session_generation"] != gen || action == "stop") fail("wrong destination");
            if (action != "acquire" && a["lease_id"] != "owner") fail("wrong lease");
            if (action == "acquire" && (a["frame_seq"].toInteger() != seq-1000 || a["window_binding"] != "control")) fail("wrong frame");
            if (action == "key_down" && a["scancode"].toInt() != 30) fail("wrong key");
            if (action == "key_down" && fault == "disconnect") fail("uncertain");
            r["action"] = fault == "close" && action == "close" ? "invalid" : action;
            r["leaseId"] = "owner";
            r["leaseMs"] = fault == "ttl" ? 5001 : 5000;
            return r;
        }
        if (tool != "yomori_frames") fail("fallback");
        const auto id = a["stream"].toString();
        r["stream"] = id;
        r["width"] = 1920; r["height"] = 1080; r["format"] = "bgra8"; r["adapterLuid"] = "42";
        if (action == "open") {
            if (a["scope"] != "window" || a["process_exe"] != "Client-Win64-Shipping.exe") fail("wrong scope");
            r["stream"] = QString(32,QChar('a'+opens++));
            r["scope"] = "window"; r["forInput"] = a.value("for_input");
            if (a["for_input"].toBool()) control = r["stream"].toString();
            if (fault == "generation" && opens > 1) r["sessionGeneration"] = QString(32,'e');
        } else if (action == "acquire") {
            r["sourceSeq"] = ++seq; r["slotGeneration"] = id;
            stamp = QDateTime::currentMSecsSinceEpoch() - (fault == "stale" ? 5000 : 0);
            r["capturedAtMs"] = stamp; r["resource"] = "Local\\YomoriRead_" + id;
            r["stride"] = fault == "stride" ? 1 : 7680; r["length"] = 8294416;
            if (fault == "adapter") r["adapterLuid"] = "43";
        } else if (action == "release") {
            r["sourceSeq"] = seq; r["capturedAtMs"] = stamp;
            r["frameSeq"] = id == control ? seq - 1000 : seq;
            r["windowBinding"] = id == control ? "control" : fault == "window" && opens > 1 ? "changed" : "preview";
            if (fault == "receipt") r["channelId"] = "other";
        } else if (action == "close") r["closed"] = true;
        else fail("bad action");
        return r;
    }
};
}
class DeviceTest : public QObject {
    Q_OBJECT
    Config cfg;
  private slots:
    void initTestCase() {
        QTemporaryDir d;
        writeJson(d.path()+"/yomori.json",{{"port",23100},{"channel",channel},{"name","fixture"},{"process","Client-Win64-Shipping.exe"}});
        cfg = Yomori::configure(Config::defaults(),d.path());
        cfg.save(d.path()+"/test.json");
        Yomori::validate(Config::load(d.path()+"/test.json"));
    }
    void preview() {
        qApp->setProperty("yomoriCheck",true);
        auto f = new Fake;
        Yomori d(cfg,std::unique_ptr<Fake>(f));
        QVERIFY(f->actions.isEmpty());
        QVERIFY(!previewImage(*d.latest()).isNull());
        auto s = d.verify();
        QCOMPARE(s["input_events"].toInt(),0);
        QCOMPARE(s["stream_closes"].toInt(),2);
        QCOMPARE(f->actions,QStringList({"acquire","renew","close"}));
        QVERIFY_EXCEPTION_THROWN(d.arm(true),std::exception);
        qApp->setProperty("yomoriCheck",false);
    }
    void reject() {
        for (auto reason : {"busy","stride","adapter","stale","receipt"}) {
            auto f = std::make_unique<Fake>(); f->fault = reason;
            QVERIFY_EXCEPTION_THROWN(Yomori(cfg,std::move(f)),std::exception);
        }
        for (auto reason : {"generation","window","ttl"}) {
            auto f = std::make_unique<Fake>(); f->fault = reason;
            Yomori d(cfg,std::move(f));
            QVERIFY_EXCEPTION_THROWN(d.arm(true),std::exception);
            QVERIFY(!d.latest());
        }
        auto wrong = cfg; wrong.set("kmbox.protocol","sendinput");
        QVERIFY_EXCEPTION_THROWN(Yomori::validate(wrong),std::exception);
    }
    void control() {
        auto f = new Fake;
        Yomori d(cfg,std::unique_ptr<Fake>(f));
        d.arm(true);
        d.command({{"op","absolute"},{"width",1920},{"height",1080},{"x",20},{"y",80}});
        d.command({{"op","button"},{"name","left"},{"down",true}});
        d.command({{"op","key"},{"code",4},{"down",true}});
        d.arm(false);
        QCOMPARE(f->actions,QStringList({"acquire","move","mouse_down","key_down","close"}));
        QVERIFY(!d.snapshot()["armed"].toBool());
        QVERIFY(d.shutdown().isEmpty());
        QCOMPARE(d.snapshot()["stream_closes"].toInt(),3);
    }
    void uncertain() {
        for (auto reason : {"disconnect","close"}) {
            auto f = new Fake; f->fault = reason;
            Yomori d(cfg,std::unique_ptr<Fake>(f)); d.arm(true);
            if (f->fault == "disconnect") {
                QVERIFY_EXCEPTION_THROWN(d.command({{"op","key"},{"code",4},{"down",true}}),std::exception);
                QCOMPARE(f->actions.count("key_down"),1);
            } else {
                QVERIFY_EXCEPTION_THROWN(d.arm(false),std::exception);
                QVERIFY(d.snapshot()["cleanup_error"].toBool());
            }
            QVERIFY(!d.shutdown().isEmpty());
            QCOMPARE(f->actions.count("close"),1);
        }
    }
    void watchdog() {
        Yomori d(cfg,std::make_unique<Fake>()); d.arm(true);
        QTRY_VERIFY_WITH_TIMEOUT(!d.snapshot()["armed"].toBool(),3000);
        QCOMPARE(d.snapshot()["lease_closes"].toInt(),1);
    }
};
QTEST_GUILESS_MAIN(DeviceTest)
#include "yomori_tests.moc"
