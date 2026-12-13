// USB keyboard usage -> set 1 scancode. Bit 8 denotes the E0 prefix.
static int scan(int usage) {
    static constexpr int codes[] = {
        0,0,0,0, 30,48,46,32,18,33,34,35,23,36,37,38,50,49,24,25,16,19,31,20,22,47,17,45,21,44,
        2,3,4,5,6,7,8,9,10,11, 28,1,14,15,57,12,13,26,27,43,0,39,40,41,51,52,53,58,
        59,60,61,62,63,64,65,66,67,68,87,88, 0,70,0,0x152,0x147,0x149,0x153,0x14f,0x151,
        0x14d,0x14b,0x150,0x148,69,0x135,55,74,78,0x11c,79,80,81,75,76,77,71,72,73,82,83};
    static constexpr int modifiers[] = {29,42,56,0,0x11d,54,0x138,0};
    const int value = usage >= 224 && usage <= 231 ? modifiers[usage-224] :
        usage >= 0 && usage < int(std::size(codes)) ? codes[usage] : 0;
    require(value != 0, "不支持此键码");
    return value;
}
void Yomori::send(const Json &q) {
    const auto op = q["op"].toString();
    require(!q["game_entry_window"].toBool(), "不允许切换输入目标");
    if (op == "key" || op == "button") {
        require(q["down"].isBool(), "缺少按键状态");
        const bool down = q["down"].toBool();
        if (op == "key") {
            const int code = q["code"].toInt(-1), sc = scan(code);
            if (keys_.contains(code) == down) return;
            input(down ? "key_down" : "key_up", {{"scancode",sc & 255},{"extended",sc > 255}});
            if (down) keys_.insert(code); else keys_.remove(code);
        } else {
            const auto button = q["name"].toString();
            const int bit = button == "left" ? 1 : button == "right" ? 2 : button == "middle" ? 4 : 0;
            require(bit, "无效鼠标键");
            if (bool(buttons_ & bit) == down) return;
            Json args{{"button",button}};
            if (down) { args["x"] = point_.x(); args["y"] = point_.y(); }
            input(down ? "mouse_down" : "mouse_up", args);
            if (down) buttons_ |= bit; else buttons_ &= ~bit;
        }
    } else if (op == "absolute" || op == "move") {
        const bool relative = op == "move";
        require(relative || dimensions(q), "坐标系不匹配");
        const auto x = q["x"].toInt(-10000), y = q["y"].toInt(-10000);
        require(x > -1920 && x < 1920 && y > -1080 && y < 1080, "位移超出窗口范围");
        const auto p = QPoint(x,y) + (relative ? point_ : QPoint());
        require(QRect(0,0,1920,1080).contains(p), "目标在窗口以外");
        input("move", {{"x",p.x()},{"y",p.y()}});
        point_ = p;
    } else if (op == "wheel") {
        const int delta = q["steps"].toInt();
        require(delta && delta >= -24 && delta <= 24, "滚轮步数无效");
        input("wheel", {{"delta",delta},{"x",point_.x()},{"y",point_.y()}});
    } else fail("Yomori 不支持该动作");
}
