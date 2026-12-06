# 实机记录与证据索引

以下是星铁 4.7.0、1920×1080、Gamer2 内嵌 Yomori 通道的监督式实机观察。截图和详细日志保留在本机 `runs/yomori/hsr-kitchen-gamer2-98dc60a8/`，不随包分发；未修改历史截图或把重复分数当成重复文件。

| 关卡或状态 | 正式观察 | 本机证据 |
| --- | --- | --- |
| 1-1 / 1-2 | 495/400；900/800 | `day1-success-495.png`；`day2-final-900.png` |
| 2-1 / 2-2 | 1,272/1,200；1,902/1,800 | `stage21-success-1272.png`；`stage22-success-1902.png` |
| 2-3 / 2-4 | 2,526/2,400；4,598/4,400 | `stage23-success-2526.png`；`stage24-success-4598.png` |
| 3-1 | 3,317/3,300，12 位；漫画已提交 | `stage31-success-3317.png`；`stage31-hub-after.png` |
| 3-2 | 4,260/4,200，12 位 | `stage32-success-4260.png` |
| 第三话升级 | 9/9，赶稿进度 60%；餐盘已自动放置 | `stage32-upgrade-hub.png`；`stage32-plate-upgraded.png` |
| 3-3 | 「挑战成功」，目标 5,100、完成度 101%；回到主页确认营业 3/4 | `stage33-resume-e-final.png`；`stage33-return.png` |
| 3-4 | DS 正式结算「挑战成功」6,057/6,000，逐件核对 16 单。提交漫画后确认第三话营业 4/4、升级 9/9 | `stage34-ds-final.png`、`stage34-ds-hub-after.png`、`supervised-stage34-rev-ds/snapshot.sha256.json` |
| 第四话解锁 | 完成第三话剧情后，赶稿 80%，第四话营业 0/3。以 8,888 像素金币将冰淇淋机升满，设备可自动开始补冰 | `stage41-hub.png`、`stage41-shop-ice-upgraded.png` |
| 4-1 开局 | 目标 6,500。刃到访，教程显示火爆计数 0/6 | `stage41-start-review.png`、`stage41-visit-ready.png` |
| 4-1 狂热时刻 | D 在第六笔送餐后观察到刃接管甜品制作，结算 2,990/6,500。E 实机确认一份备餐芭菲送达，下一笔未通过脚本确认，结算 3,110/6,500 | `stage41-d-fire.png`、`stage41-d-final.png`、`stage41-e.log`、`stage41-e-final.png` |
| 4-1 狂热过渡与重复豆腐 | F 在狂热特效过渡时停手，结算 3,260/6,500。G 确认同席两份芭菲逐件扣减，豆腐拖后两帧显示 2→1 且一枚豆腐图标变暗，槽位仍可见，脚本未确认该笔。G 结算 3,630/6,500 | `stage41-f-snapshot.sha256.json`、`stage41-g-snapshot.sha256.json` |
| 4-1 狂热散菜 | H 确认第一份豆腐扣减，第二份拖后两帧仍显示原单只欠两鱼，结算 3,630/6,500。I 的散鱼拖后同席 2→1，未捕捉到选中烤位的消耗，结算 3,920/6,500 | `stage41-h-snapshot.sha256.json`、`stage41-i-snapshot.sha256.json` |
| 4-1 狂热双三鱼盘 | J 从左、中备餐位交齐同桌两份三鱼盘。后续一桌闪绿时漏读两条鱼，第二份豆腐拖后停手。正式结算 4,330/6,500 | `stage41-j-final.png`、`stage41-j-snapshot.sha256.json` |
| 4-1 狂热结束 | K 交齐一桌双芭菲、豆腐和鱼。另一桌的散鱼拖后，普通营业恢复，两帧均显示该桌只差一鱼。脚本停手，正式结算 3,440/6,500 | `stage41-k-final.png`、`stage41-k-snapshot.sha256.json` |
| 4-1 狂热六件套餐 | L 将双芭菲、双豆腐、双散鱼逐件交齐。狂热结束后恢复普通营业并继续出餐。正式结算 4,450/6,500 | `stage41-l-final.png`、`stage41-l-snapshot.sha256.json` |
| 4-1 狂热后留存成品 | M 狂热期间交齐两桌，回到普通营业后交齐双鱼余单。结束前工作台和中间备餐位各有三球，右侧还有三豆腐。脚本未使用这些成品。正式结算 5,740/6,500 | `stage41-m-final.png`、`stage41-m-snapshot.sha256.json` |
| 4-1 正式通关 | N 逐件核对 10 单，正式结算「挑战成功」6,950/6,500。继续后提交漫画，第四话营业 1/3 | `stage41-n-final.png`、`stage41-n-snapshot.sha256.json`、`stage41-n-comic-submitted.png` |
| 4-3 烤炉满级与 Boss 通关 | 商店以 12,999 金币将「鲷鱼烧」烤炉升满（剩余 8,653）。4-3 目标 18,888：经 `skills/kitchen.py` 自动完成第 1 波 5 芭菲（触发 `0/1` 狂热）与第 2 波 5 装盘菜（4,450），随后通过 `game_act` 依序拖送整筐草莓/蓝莓/油豆腐（+12,156）、整台烤炉/冰机/冰槽/餐盘（+16,208）及白巧牌架（+4,052），正式结算「挑战成功」36,866/18,888（195%，1 位顾客，持有像素金币 45,519）。绘制并提交结局漫画后进入第四话尾声剧情 | `stage43-shop-grill-max.png`、`stage43-savemyliver-success-36866.png`、`stage43-comic-drawn.png`、`fixtures/stage43_success_36866.png` |
| 4-2 正式通关（SaveMyLiver 0.2.0） | 迁移为 `graph.yaml` + `skills/kitchen.py` 后，首轮整局实机结算 9,560/10,000（19 位顾客，95%）；补充单席复核与狂热备餐位周转后，经 `settlement_retry` 自动重开并达成「挑战成功」11,510/10,000（21 位顾客，115%）。点击继续返回主页确认第四话营业进度 2/3、持有像素金币 21,652 | `stage42-savemyliver-success-11510.png`、`stage42-savemyliver-hub-2of3.png`、`fixtures/stage42_success_11510.png` |
| 4-2 开场 | 经营目标 10,000，首次取帧时剩余 2:00，火爆计数 0/6。A 等待开局计时超时，结算 0/10,000。B 重试开局读到约 148 秒并接手营业 | `stage42-entry-confirm.png`、`stage42-live-review.png`、`stage42-a-snapshot.sha256.json` |
| 4-2 狂热与留存成品 | B 在首次狂热过渡时停手，结算 3,370/10,000。C 交齐双三鱼盘和双芭菲双豆腐，恢复普通营业后误认左格鱼叠，结算 5,350/10,000。D 确认 8 单，最后一次豆腐拖后座位在普通营业为空，结算 6,440/10,000。E 末段尚有工作台芭菲与右格三鱼盘，结算 2,960/10,000 | `stage42-b-snapshot.sha256.json`、`stage42-c-snapshot.sha256.json`、`stage42-d-snapshot.sha256.json`、`stage42-e-snapshot.sha256.json` |
| 4-2 第二次狂热 | F 确认 10 单，正式结算 8,220/10,000，第二次狂热在约剩 2.4 秒时开始。G 确认 11 单，第二次狂热切换后散鱼结果未确认，正式结算 7,320/10,000 | `stage42-f-snapshot.sha256.json`、`stage42-g-snapshot.sha256.json` |
| 4-2 离席与剩菜 | H 的客人离席且芭菲仍在，结算 3,340/10,000。I 恢复普通营业并确认 11 单，结算 7,410/10,000。J 实测狂热后优先短整单，末段工作台仍有三鱼盘，结算 4,160/10,000 | `stage42-h-snapshot.sha256.json`、`stage42-i-snapshot.sha256.json`、`stage42-j-snapshot.sha256.json` |
| 4-2 狂热最后一条鱼 | K 拖送后，同席空位与烤架就绪同时可见，未确认取鱼。正式结算 3,830/10,000。离线回放验证两次稳定空位读取后可继续接单，原单仍未确认 | `stage42-k-snapshot.sha256.json` |
| 4-2 狂热最后一份豆腐 | L 拖送后，同席空位与豆腐槽满同时可见，未确认消耗。正式结算 3,820/10,000。离线回放验证两次稳定空位读取后的恢复 | `stage42-l-snapshot.sha256.json` |
| 4-2 狂热图标与落盘标记 | M 确认 9 单，正式结算 5,820/10,000。入场帧记录了左备餐位的豆腐冰淇淋和中右席的双三鱼盘。N 实机在散鱼拖后的稳定空位恢复营业，正式结算 7,080/10,000。末段豆腐冰淇淋落盘后的原帧支持缩小成品和标记裁框 | `stage42-m-snapshot.sha256.json`、`stage42-n-snapshot.sha256.json` |
| 4-2 狂热双三鱼盘 | O 在约剩 92 秒时进入首次狂热，核对同席双三鱼盘逐件扣减。约剩 11 秒进入第二次狂热，末段一桌仍欠一鱼。确认 11 单，正式结算 8,710/10,000 | `stage42-o-snapshot.sha256.json`、`stage42-o-final.png` |
| 4-2 狂热后工作台占用 | P 确认 9 单，结算 6,370/10,000。恢复普通营业后，工作台三鱼盘与左备餐位豆腐冰淇淋并存。用留存原帧确认较早的左备餐位成品也可匹配同类订单 | `stage42-p-snapshot.sha256.json` |
| 4-2 整单与设备核查 | Q 第二次狂热在约剩 2.5 秒开始，结算 8,370/10,000。商店显示 10,142 金币，烤炉升满需要 12,999。R 实机核对豆腐冰淇淋落盘标记和订单扣减，结算 6,250/10,000 | `stage42-q-snapshot.sha256.json`、`stage42-q-shop.png`、`stage42-r-snapshot.sha256.json` |
| 4-2 进攻节奏 | S 首次狂热在约剩 62 秒开始，结算 6,180/10,000。T 确认 12 单，收尾火爆计数 5/6，结算 7,980/10,000。T 未触发预备的工作台清理分支 | `stage42-s-snapshot.sha256.json`、`stage42-t-snapshot.sha256.json` |
| 4-2 狂热补读与留存菜 | U 结算 2,730/10,000，末份豆腐拖后订单卡和耐心条消失，后续回放确认可恢复营业。V 结算 5,660/10,000，末帧确认工作台和左格三豆腐、中格豆腐冰淇淋及右格芭菲。W 结算 6,950/10,000 | `stage42-u-snapshot.sha256.json`、`stage42-v-snapshot.sha256.json`、`stage42-w-snapshot.sha256.json` |
| 4-2 狂热成品补充 | X 确认 10 单，结算 8,100/10,000。Y 约剩 14.5 秒进入第二次狂热，末段未确认出餐，结算 7,290/10,000。原帧核实左右三豆腐和中格三球 | `stage42-x-snapshot.sha256.json`、`stage42-y-snapshot.sha256.json` |
| 4-2 狂热芭菲离席 | Z 正式结算 3,320/10,000。右席订单卡消失且源盘仍为芭菲。离线回放确认补读第二帧后可恢复营业 | `stage42-z-snapshot.sha256.json` |
| 4-2 两次狂热 | AA 确认 11 单，正式结算 6,680/10,000。AB 确认 11 单，正式结算 7,890/10,000，约剩 21 秒触发第二次狂热，结束前确认送出工作台上的三鱼盘 | `stage42-aa-snapshot.sha256.json`、`stage42-ab-snapshot.sha256.json` |
| 4-2 晚段鱼豆腐叠盘 | AB 保存帧中右席的鱼豆腐叠盘订单与右侧盘位匹配。离线回放确认可选择该单，并在 38 张历史狂热帧中检查盘位无重复 | `stage42-ab-stage34-explore-frenzy-late.png` |
| 4-2 右盘鱼豆腐叠盘与熟鱼识别 | AC 正式结算 4,760/10,000，确认 6 单，其中一单使用狂热右盘鱼豆腐叠盘。双鱼单发生 2→1 时，最左烤位由带闪光的熟鱼变为生坯。离线回放验证该烤位需结合颜色和闪光判读 | `stage42-ac-snapshot.sha256.json` |
| 4-2 狂热后工作台预做 | AD 确认 10 单，正式结算 7,460/10,000。首次狂热约剩 85 秒触发。恢复普通营业后，工作台芭菲在约剩 63 秒时做好，直到约剩 43 秒才匹配下一张订单 | `stage42-ad-snapshot.sha256.json` |
| 4-2 狂热末条鱼 | AE 确认 6 单，正式结算 4,280/10,000。狂热中，余单仅一条鱼时拖出后，该席订单卡和耐心条消失，HUD 从 3,270 升至 4,280，鱼槽仍显示可用。脚本在该拖动后停手 | `stage42-ae-snapshot.sha256.json` |
| 4-2 三球余单 | AF 确认 12 单，结算 7,570/10,000。鱼豆腐叠盘拖后，同一顾客的三球余单带着新增标记重现。AG 确认 12 单，结算 8,280/10,000，收尾火爆计数 5/6 | `stage42-af-snapshot.sha256.json`、`stage42-ag-snapshot.sha256.json` |
| 4-2 工作台清理与复测 | AH 的清理拖动后，工作台仍显示同一份三鱼盘，清理未确认。AI 移除该尝试后核对 11 单，正式结算 8,590/10,000；末帧火爆计数 5/6 | `stage42-ah-snapshot.sha256.json`、`stage42-ai-snapshot.sha256.json` |
| 4-2 狂热豆腐空位 | AJ 正式结算 3,790/10,000。末件豆腐拖出后同席连续读空，第二帧的豆腐槽受转场影响全部读空。回放核对了连续空位恢复营业和短暂空位拒绝；这笔未计入确认单数 | `stage42-aj-snapshot.sha256.json` |
| 4-2 双鱼余单复核 | AK 确认 11 单，正式结算 6,690/10,000。右席双鱼扣为单鱼，已送图标变暗，原选烤位消耗未确认。用两张原帧回放复核同客余单并排除原选烤位 | `stage42-ak-snapshot.sha256.json` |
| 4-2 跨租约芭菲与工作台叠盘 | AL 确认跨租约接回右席最后一份芭菲并清单。首次狂热恢复营业后，左席出现单点鱼豆腐叠盘，工作台已有相符成品，原版本漏过这笔出餐。正式结算 5,050/10,000 | `stage42-al-snapshot.sha256.json` |
| 4-2 工作台成品复测 | AM 确认 11 单，正式结算 7,090/10,000。狂热后交付工作台的芭菲并完成同席鱼余单。末段送出右侧三鱼盘，鱼豆腐叠盘仍待交。工作台叠盘模板在 AL 的 23 张帧中完成位置回放 | `stage42-am-snapshot.sha256.json` |
| 4-2 双鱼余单与第二次狂热 | AN 核对换烤位后完成六件单，确认共 10 单，正式结算 6,590/10,000。末鱼拖送后第二次狂热的标题和状态条先出现，目标数字稍后稳定。原帧回放验证限时补读可识别完整状态 | `stage42-an-snapshot.sha256.json` |
| 4-2 狂热结束空席 | AO 最后一份散鱼拖后，原席订单卡和耐心条在狂热结束过渡帧持续清空，所选鱼格消耗未确认。正式结算 3,930/10,000。原帧正例与订单恢复反例均验证只发一次拖动，不计该单 | `stage42-ao-snapshot.sha256.json` |
| 4-2 狂热结束后续营业 | AP 狂热中末鱼拖后核对稳定空席，恢复营业。确认 11 单，第二轮火爆计数停在 5/6，正式结算 7,790/10,000 | `stage42-ap-snapshot.sha256.json` |
| 4-2 两轮狂热 | AQ 第二次狂热约剩 12 秒时开始，核对左席双芭菲与双散鱼全单。确认 14 单，正式结算 9,300/10,000（93%） | `stage42-aq-snapshot.sha256.json`、`stage42-aq-final.png` |
| 4-2 第二轮狂热末段 | AR 确认 11 单，第二次狂热约剩 5 秒开始，结算 8,070/10,000。AS 确认 10 单，约剩 7 秒开始第二次狂热，结算 7,770/10,000。原帧验证末段现成芭菲加双鱼估时，以及新增备餐位成品识别 | `stage42-ar-snapshot.sha256.json`、`stage42-as-snapshot.sha256.json` |
| 4-2 狂热后保留成品 | AT 确认 9 单，正式结算 6,250/10,000。末段从左备餐位交付豆腐冰淇淋并清单；另一次双散鱼扣为单鱼时，原选格消耗不明且无另一条确认熟鱼，未补拖 | `stage42-at-snapshot.sha256.json` |
| 4-2 第二次狂热提前 | AU 在约剩 29 秒时进入第二次狂热，完成 15 个已核验整单；正式结算 9,830/10,000，差 170 分 | `stage42-au-snapshot.sha256.json`、`stage42-au-final.png` |
| 4-2 狂热切换与工作台叠盘 | AV 第二次狂热约剩 20 秒进入，首帧仅有一份可用三鱼盘对应双份单；未送该份，正式结算 6,970/10,000。AW 送出工作台保留的鱼豆腐叠盘并确认扣单，正式结算 6,490/10,000 | `stage42-av-snapshot.sha256.json`、`stage42-aw-snapshot.sha256.json` |
| 4-2 双三鱼盘与占台对照 | AX 首次狂热核对双三鱼盘 `2→1→0`，确认 12 单、结算 8,230/10,000。AY 狂热产出的三鱼盘留在工作台，三桌送出配菜后均剩双芭菲，确认 6 单、结算 4,330/10,000 | `stage42-ax-snapshot.sha256.json`、`stage42-ay-snapshot.sha256.json` |
| 4-2 右备餐位豆腐冰淇淋 | AZ 首次狂热从右侧备餐位交付豆腐冰淇淋并确认清单。确认 12 单、结算 7,380/10,000。末段一笔「芭菲＋双鱼」扣为「芭菲＋单鱼」，原选鱼位消耗未确认且没有替代熟鱼，未补拖；未命中三鱼盘暂存试验 | `stage42-az-snapshot.sha256.json` |
| 4-2 第二次狂热双三鱼盘 | BA 正式结算 4,570/10,000；首次狂热首帧未见匹配的可用成品。BB 约剩 14 秒进入第二次狂热，确认同席双三鱼盘 `2→1→0` 及右侧鱼豆腐叠盘 `1→0`。确认 14 单，正式结算 9,100/10,000 | `stage42-ba-snapshot.sha256.json`、`stage42-bb-snapshot.sha256.json` |
| 4-2 狂热末鱼未确认 | BC 首次狂热的双散鱼先核对 `2→1`；末鱼拖后订单卡、耐心读数都归零，但未确认所选烤位消耗，且客人仍可见。未补拖，正式结算 4,030/10,000 | `stage42-bc-snapshot.sha256.json`、`stage42-bc-final.png` |
| 4-2 狂热末豆腐未确认 | BD 确认 5 单，正式结算 3,770/10,000。狂热中末件豆腐拖后未读出剩菜，但席位和原豆腐来源未确认清空。停手，不补拖 | `stage42-bd-snapshot.sha256.json`、`stage42-bd-final.png` |
| 4-2 两轮狂热与余鱼续单 | BE 正式结算 8,340/10,000，确认 13 单。首次狂热中双散鱼扣为单鱼，所选鱼格消耗不明；回到普通营业后核对余鱼交付。第二次狂热约剩 19 秒开始 | `stage42-be-snapshot.sha256.json`、`stage42-be-final.png` |
| 4-2 狂热切回普通营业 | BF 正式结算 3,670/10,000，确认 5 单。同席双散豆腐核对 `2→1`，末件拖后画面已离开完整狂热状态，原豆腐位消耗未核实；停手，不补拖 | `stage42-bf-snapshot.sha256.json`、`stage42-bf-final.png` |
| 4-2 双芭菲起手与三球完工 | BG 拒绝来不及完成的双芭菲散菜起手，下一租约从芭菲开始并核对同席清单。三球三次落盘后整盘模板未达旧阈值，未送。确认 7 单，正式结算 5,220/10,000 | `stage42-bg-snapshot.sha256.json`、`stage42-bg-final.png` |
| 4-2 狂热多件余单离席 | BH 确认 5 单，正式结算 44%，未达标。一笔双豆腐加双鱼拖后原席未读出订单，客人区域明显变化，但原豆腐位仍可见；未补拖。后续原帧回放验证稳定空席可继续、订单返回仍停止，均不计该拖送 | `stage42-bh-snapshot.sha256.json`、`stage42-bh-final.png` |
| 4-2 空档预制实机使用 | BI 在约剩 53 秒且无可立即执行的整单时预制并存芭菲，工作台清空；后续用该份芭菲完成同席四件单。确认 10 单，正式结算 7,330/10,000 | `stage42-bi-snapshot.sha256.json`、`stage42-bi-final.png` |
| 4-2 两轮狂热复测 | BJ 确认 10 单，正式结算 7,850/10,000。第二次狂热约剩 18 秒开始，两个末豆腐拖后只确认空席，未计这两单 | `stage42-bj-snapshot.sha256.json`、`stage42-bj-final.png` |
| 4-2 末豆腐空席复核未通过 | BK 确认 6 单，正式结算未到目标。末件豆腐拖后两帧未读出原单，但第二帧耐心区变化未达到连续空席阈值，来源也未确认；停手，不补拖 | `stage42-bk-snapshot.sha256.json`、`stage42-bk-final.png` |
| 4-2 狂热三鱼盘跨阶段续单 | BL 在狂热中交第一份三鱼盘，回到普通营业后从右备餐位交第二份并清同席原单。确认 11 单；第二次狂热约剩 2 秒开始，正式结算未达标 | `stage42-bl-snapshot.sha256.json`、`stage42-bl-final.png` |
| 4-2 第二次狂热晚段三球 | BM 在约剩 8 秒开始第二次狂热，并交付三球 `1→0`。确认 13 单，正式结算 9,730/10,000，差 270 分 | `stage42-bm-snapshot.sha256.json`、`stage42-bm-final.png` |
| 4-2 三豆腐盘占台 | BN 中末段九张原帧均识别工作台三豆腐盘和可用冰。多桌配菜送出后仍欠双芭菲；确认 9 单，正式结算 5,600/10,000 | `stage42-bn-snapshot.sha256.json`、`stage42-bn-final.png` |
| 4-2 三球跨租约与末段双芭菲 | BO 从普通营业制作三球，下一租约完成核对交付；第二次狂热约剩 11 秒开始，核对双芭菲清单。确认 13 单，正式结算 8,540/10,000 | `stage42-bo-snapshot.sha256.json`、`stage42-bo-final.png` |
| 4-2 末段豆腐冰淇淋 | BP 在约剩 1.8 秒时核对末件豆腐冰淇淋清单；共确认 12 单，正式结算未达标，数字首位未可靠读出 | `stage42-bp-snapshot.sha256.json`、`stage42-bp-final.png` |
| 4-2 二次狂热与暂存探针 | BQ 约剩 21 秒进入第二次狂热，核对三豆腐盘清单；另一席末豆腐仅确认空席，不计单。共确认 12 单，正式结算 8,240/10,000（82%）。未触发暂存探针 | `stage42-bq-snapshot.sha256.json`、`stage42-bq-final.png` |
| 4-2 六件单跨租约 | BR 逐件核对双芭菲、双豆腐、双鱼，跨租约交齐；第二次狂热约剩 24 秒开始，约剩 3.2 秒确认第 13 单。正式结算 8,530/10,000 | `stage42-br-snapshot.sha256.json`、`stage42-br-final.png` |
| 4-2 单轮狂热复测 | BS 确认 8 单。首轮狂热中核对一份三鱼盘扣减，未见第二轮；正式结算失败，营业额数字未可靠读出 | `stage42-bs-snapshot.sha256.json`、`stage42-bs-final.png` |
| 4-2 末段保留盘与短整单 | BT 正式结算 7,500/10,000，确认 11 单。末段同帧见「豆腐＋双鱼」和足量散料；保留盘分支约剩 6.5 秒时先交四件单的一份芭菲，未清单 | `stage42-bt-snapshot.sha256.json`、`stage42-bt-final.png` |
| 4-2 狂热三球与三豆腐组合 | BU 在第二轮核对单三球及同席「三球＋三豆腐」逐件清单。确认 14 单，正式结算 8,820/10,000 | `stage42-bu-snapshot.sha256.json`、`stage42-bu-final.png` |
| 4-2 第二轮无已核验匹配 | BV 确认 10 单，正式结算 7,090/10,000。约剩 12 秒进入第二轮狂热，未确认可交付的匹配成品，不据盘位存在推断菜品 | `stage42-bv-snapshot.sha256.json`、`stage42-bv-final.png` |
| 4-2 末鱼未确认停手 | BW 确认 11 单，正式结算失败。第二轮跨租约续六件单，首条鱼扣减已核验，剩约 3.3 秒时末鱼不满足确认，未重拖 | `stage42-bw-snapshot.sha256.json`、`stage42-bw-final.png` |
| 4-2 末豆腐未确认停手 | BX 首轮末件豆腐拖后读到空卡，原豆腐位仍可见，耐心区变化不足以核验空席。未重拖，正式结算 3,470/10,000 | `stage42-bx-snapshot.sha256.json`、`stage42-bx-final.png` |
| 4-2 晚段六件清单 | BY 第二轮核对双芭菲、双豆腐与双鱼逐件清单。确认 11 单，正式结算 7,480/10,000 | `stage42-by-snapshot.sha256.json`、`stage42-by-final.png` |
| 4-2 末段跨租约双芭菲 | BZ 最后一桌跨租约交了两份芭菲，仍欠双豆腐。确认 11 单，正式结算 8,610/10,000 | `stage42-bz-snapshot.sha256.json`、`stage42-bz-final.png` |
| 4-2 双豆腐冰淇淋估时复测 | CA 确认 10 单，正式结算 7,890/10,000。日志未见双豆腐冰淇淋订单，调整过的两勺估时仍只在离线对照中验证 | `stage42-ca-snapshot.sha256.json`、`stage42-ca-final.png` |
| 4-2 三鱼盘切换后余项 | CB 首件拖后左盘消失，普通营业识别器未读到原卡；同席原帧仍有一份三鱼盘余项。运行器停手未重拖，正式结算失败（41%） | `stage42-cb-snapshot.sha256.json`、`stage42-cb-final.png` |
| 4-2 一轮狂热复测 | CC 确认 8 单，末段充能 3/6；未复现双三鱼盘切换场景。正式结算 5,950/10,000 | `stage42-cc-snapshot.sha256.json`、`stage42-cc-final.png` |
| 4-2 已排除座位与新订单 | CC 原帧在约剩 57 秒时识别保留芭菲和两桌匹配订单；日志中两席刚因未确认末豆腐而排除，未复查出新的普通营业空席。CD 正式结算 6,520/10,000 | `stage42-cc-snapshot.sha256.json`、`stage42-cd-snapshot.sha256.json` |
| 4-2 组合三鱼盘核验停手 | CE 送「三球＋三鱼盘」首件后转回普通营业，原盘仍可见且余项未确认，未重复拖送。确认 6 单，正式结算失败（45%） | `stage42-ce-snapshot.sha256.json`、`stage42-ce-final.png` |
| 4-2 新顾客复核后清单 | CF 在末豆腐只确认空席后，复核同席新顾客，随后核对双芭菲、豆腐、鱼全部交齐。旧单未计；共确认 11 单，正式结算 7,760/10,000 | `stage42-cf-snapshot.sha256.json`、`stage42-cf-final.png` |
| 4-2 晚段三鱼盘清单 | CG 确认 14 单，第二轮中约剩 4.5 秒发出三鱼盘并核对清单。正式结算失败（94%） | `stage42-cg-snapshot.sha256.json`、`stage42-cg-final.png` |
| 4-2 末段长单对照 | CH 确认 8 单，正式结算 6,380/10,000，未进入第二轮。CI 据 CG 的时钟和库存离线复核最后 5 秒四件以上狂热订单估时；实机收益未验证 | `stage42-ch-snapshot.sha256.json`、`stage42-cg-snapshot.sha256.json` |
| 4-2 终局充能差一 | CI 确认 12 单，末段约剩 3 秒清芭菲，充能停在 5/6；正式结算 9,050/10,000，未进入第二轮 | `stage42-ci-snapshot.sha256.json`、`stage42-ci-final.png` |
| 4-2 商店复核与交稿酬劳 | CJ 失败后复查商店：像素金币约 10,142，烤炉需 12,999，未购买。已领取的第三个交稿节点给星琼、遗失晶块和信用点，不给像素金币 | `stage42-cj-snapshot.sha256.json`、`stage42-cj-shop.png`、`stage42-cj-payment-stable.png` |
| 4-2 三鱼盘开工库存 | CK 首条鱼落盘后未再次确认 `Q`，未补按，结算失败（41%）。CL 增加三格熟鱼与 `Q` 就绪交集的开工检查；原帧与满量对照通过，尚待实机 | `stage42-ck-snapshot.sha256.json`、`stage42-ck-final.png` |
| 4-2 末件与狂热切换 | CL 正式失败，确认 12 单，第二轮约剩 2.6 秒。CM 将完整狂热 HUD 与普通交付确认分开轮询；CJ 原帧与缺目标区对照通过，实机耗时待核对 | `stage42-cl-snapshot.sha256.json`、`stage42-cj-snapshot.sha256.json` |
| 4-2 快切换实测 | CM 在触发叠盘后 1.34 秒识别完整狂热 HUD，触发单不计。确认 7 单，正式结算 5,360/10,000；首轮后仍有三鱼盘占台 | `stage42-cm-snapshot.sha256.json`、`stage42-cm-final.png` |
| 4-2 快切换复测 | CN 两次通过完整狂热 HUD 检查，耗时 1.23、1.78 秒；第二轮接手约剩 3.3 秒。确认 12 单，正式结算未达标 | `stage42-cn-snapshot.sha256.json`、`stage42-cn-final.png` |
| 4-2 末豆腐未确认 | CO 第二轮末豆腐拖后图标变暗，但托盘仍满，未独立核实取料或空席；停手未补拖。确认 11 单，正式失败 | `stage42-co-snapshot.sha256.json`、`stage42-co-final.png` |
| 4-2 首勺前切换 | CP 第六单核对后遇到狂热切换，下一芭菲首勺未发出；正式结算 3,690/10,000。CQ 以 CP 原帧与对照核验无制作输入时的安全转接，尚待实机 | `stage42-cp-snapshot.sha256.json`、`stage42-cp-final.png` |
| 4-2 新客复测与末段四件单 | CQ 再次核对并交齐替换顾客的三豆腐，未触发首勺前转接。确认 10 单，正式失败（60%）；末段双芭菲双鱼原帧齐料，但保守估时超出营业时间 | `stage42-cq-snapshot.sha256.json`、`stage42-cq-final.png` |
| 4-2 双芭菲双豆腐末件空席 | CR 第二轮接手约剩 10.9 秒；最后一次豆腐拖送只确认空席，不补记该单。确认 10 单，正式结算 8,320/10,000 | `stage42-cr-snapshot.sha256.json`、`stage42-cr-final.png` |
| 4-2 双豆腐冰淇淋清单 | CS 实机核对同桌 `2→1→0`；第二轮交齐单叠盘，末桌仍欠双散鱼。确认 12 单，正式失败（83%） | `stage42-cs-snapshot.sha256.json`、`stage42-cs-final.png` |
| 4-2 第二轮两桌余单 | CT 第二轮接手约剩 15.2 秒；两桌交付交错，末豆腐只核对空席。确认 12 单，正式结算 9,510/10,000 | `stage42-ct-snapshot.sha256.json`、`stage42-ct-final.png` |
| 4-2 叠盘迟到落料 | CU 首豆腐等待到期时为空盘，停手后的有效营业帧出现豆腐，未补按。确认 1 单，正式失败。CV 的 0.70 秒只读复查通过原帧正反例 | `stage42-cu-snapshot.sha256.json`、`stage42-cu-final.png` |
| 4-2 双鱼余单与空席 | CV 首件仅核对双鱼余项，未确认来源格；末件只核对空席。确认 9 单，正式结算 6,670/10,000 | `stage42-cv-snapshot.sha256.json`、`stage42-cv-final.png` |
| 4-2 第二轮六件整单 | CW 第二轮约剩 16.8 秒接手，同席双芭菲、双豆腐、双鱼清单；确认 14 单，正式失败（83%） | `stage42-cw-snapshot.sha256.json`、`stage42-cw-final.png` |
| 4-2 末豆腐来源未确认 | CX 狂热末件拖后图标变暗，但同客仍在、选定豆腐格仍在；未重复或补计，正式结算 4,020/10,000 | `stage42-cx-snapshot.sha256.json`、`stage42-cx-final.png` |
| 4-2 双豆腐冰淇淋与迟发狂热 | CY 再核对同席双份 `2→1→0`，确认 9 单；第二轮约剩 2.1 秒触发，正式失败 | `stage42-cy-snapshot.sha256.json`、`stage42-cy-final.png` |
| 4-2 普通营业六件整单 | CZ 逐件交齐双芭菲、双豆腐、双鱼，确认 11 单；第二轮约剩 2.9 秒，正式结算 6,290/10,000，未记录提前时限筛选命中 | `stage42-cz-snapshot.sha256.json`、`stage42-cz-final.png` |
| 4-2 狂热同席续单对照 | DA 用 CT 日志字段与模拟对照验证末段排序；实机只触发一轮，不满足末段条件。确认 8 单，正式结算 6,060/10,000 | `stage42-da-snapshot.sha256.json`、`stage42-da-final.png` |
| 4-2 首轮前六件单未交齐 | DB 启动预计 14.2 秒、耐心约 10.5 秒的六件单，核对五件后未拖最后芭菲；确认 9 单，正式结算 6,890/10,000 | `stage42-db-snapshot.sha256.json`、`stage42-db-final.png` |
| 4-2 首轮前大单筛选实测 | DC 在约剩 109.2 秒三次跳过同席同型六件候选；耐心估算提高后重列候选，未交齐。确认 11 单，正式结算 6,790/10,000，不证明提分 | `stage42-dc-snapshot.sha256.json`、`stage42-dc-final.png` |
| 4-2 首轮前筛选复测 | DD 复现首轮前大单筛选；确认 10 单，第二轮约剩 3.0 秒，正式结算 7,050/10,000 | `stage42-dd-snapshot.sha256.json`、`stage42-dd-final.png` |
| 4-2 两轮狂热与晚空台 | DE 第二轮约剩 32.2 秒触发，确认 14 单；末段三豆腐拖后旧卡消失，退出帧才读到空台，不计单、不重拖。正式失败（87%） | `stage42-de-snapshot.sha256.json`、`stage42-de-final.png` |
| 4-2 提前换租约实测 | DF 确认当前租约 10.7 秒不足以完成估时 12.3 秒的六件单，未出手换段，随后用新鲜帧逐项交齐；正式结算 5,280/10,000 | `stage42-df-snapshot.sha256.json`、`stage42-df-final.png` |
| 4-2 第二轮双三鱼盘 | DG 在约剩 8.6 秒进入第二轮，复核同一备餐位先后两份三鱼盘及同席 `2→1→0`；确认 13 单，正式结算 8,150/10,000 | `stage42-dg-snapshot.sha256.json`、`stage42-dg-final.png` |
| 4-2 末段叠盘仍未确认空台 | DH 末叠盘拖后旧卡消失，工作台变化但直到退出帧未匹配空台；未重拖、未补记。确认 10 单，正式结算 6,900/10,000 | `stage42-dh-snapshot.sha256.json`、`stage42-dh-final.png` |
| 4-2 提前换租约复测与真占台 | DI 提前换租约后核对六件整单；首轮后长时间无可行动候选，退出帧识别叠盘占台。确认 8 单，正式失败（54%） | `stage42-di-snapshot.sha256.json`、`stage42-di-final.png` |
| 4-2 狂热中豆腐格未核对到消耗 | DJ 第二轮约剩 20.5 秒触发；一笔非末件豆腐拖后同席余双鱼，来源未独立确认，停手。确认 11 单，正式结算 7,790/10,000 | `stage42-dj-snapshot.sha256.json`、`stage42-dj-final.png` |
| 4-2 租约后旧余单消失 | DK 末段只余一芭菲，但用下一租约原帧复核原卡已不见，未续送。确认 10 单，正式结算 6,280/10,000 | `stage42-dk-snapshot.sha256.json`、`stage42-dk-final.png` |
| 4-2 两次六件整单 | DL 提前换租约后交齐一单，第二轮狂热（约剩 23.0 秒）再核对一张六件单；确认 12 单，正式结算 8,220/10,000 | `stage42-dl-snapshot.sha256.json`、`stage42-dl-final.png` |
| 4-2 跨租约完成第二轮六件单 | DM 第二轮约剩 13.8 秒触发，交双芭菲和双豆腐后跨租约，再核对双鱼清单；确认 12 单，正式失败（89%） | `stage42-dm-snapshot.sha256.json`、`stage42-dm-final.png` |
| 4-2 狂热后末鱼清单与三鱼盘占台 | DN 第二轮约剩 33.3 秒触发，回普通营业后在约剩 14.2 秒核对六件单清零；退出帧三鱼盘占台、冰槽两勺。确认 12 单，正式结算 8,860/10,000 | `stage42-dn-snapshot.sha256.json`、`stage42-dn-final.png` |
| 4-2 单轮狂热与末段六件整单 | DO 首轮约剩 69.9 秒触发，核对同席双三球；约剩 9.2 秒核对六件单清零。未见第二轮，末段狂热表 4/6。确认 11 单，正式结算 7,400/10,000 | `stage42-do-snapshot.sha256.json`、`stage42-do-final.png` |
| 4-2 六件单保留菜派送原帧 | DP 约剩 61.2 秒派送制作台芭菲，三豆腐在另一备餐位；跨租约核对双鱼、双豆腐、末芭菲，约剩 48.9 秒完成整单。诊断只留一张已有核验帧，不新增采样或输入。确认 10 单，正式结算 7,330/10,000 | `stage42-dp-snapshot.sha256.json`、`stage42-dp-final.png`、`stage42-dp-stage34-explore-carry-six-s1-a32-dispatch.png` |
| 4-2 两轮狂热各核对双三鱼盘 | DQ 两轮狂热均核对同席 `2→1→0`；第二轮约剩 8.9 秒触发，约剩 4.4 秒派送末份并核对清单。确认 11 单，正式结算目标栏 9,810/10,000（98%） | `stage42-dq-snapshot.sha256.json`、`stage42-dq-final.png` |
| 4-2 三鱼盘持续占台 | DR 一轮狂热后多张原帧识别三鱼盘占制作台、旁边备餐位有芭菲；未核对可完成的匹配单或清台操作。确认 5 单，正式失败（54%） | `stage42-dr-snapshot.sha256.json`、`stage42-dr-final.png`、`stage42-dr-chapter3-attempt-last.png` |
| 4-2 狂热后单芭菲余项 | DS 首轮狂热内核对一张六件单；回普通营业后两席分别剩一芭菲，未识别可用保留芭菲。确认 6 单，正式营业额 4,740/10,000 | `stage42-ds-snapshot.sha256.json`、`stage42-ds-final.png` |
| 4-2 末段同席余单优先实机命中 | DT 第二轮约剩 14.6 秒触发；核对双芭菲后优先核对同席双豆腐，首鱼只核对订单扣减，末鱼无独立鱼位消耗证据，未计整单。确认 11 单，正式失败 | `stage42-dt-snapshot.sha256.json`、`stage42-dt-final.png`、`stage42-dt-stage34-explore-frenzy-s2-a38-uncertain-before.png` |
| 4-2 狂热订单图标渐显 | DU 送芭菲前两枚鱼图标匹配约 .79/.72，送后同位置约 .97/.96。订单向量不符，未核对扣减、未重拖。确认 5 单，正式结算 4,000/10,000 | `stage42-du-snapshot.sha256.json`、`stage42-du-final.png`、`stage42-du-stage34-explore-frenzy-s1-a32-uncertain-before.png` |
| 4-2 狂热疑似双鱼暂缓对照 | DV 首轮核对双三鱼盘，六件单跨租约核对末两份豆腐；第二轮约剩 5.1 秒触发。未命中疑似双鱼暂缓，确认 13 单，正式结算 9,100/10,000 | `stage42-dv-snapshot.sha256.json`、`stage42-dv-final.png` |
| 4-2 保留三豆腐清单与末段散鱼源位不明 | DW 狂热后核对制作台三豆腐清单，再补齐另一张六件单；末段未确认鱼拖不重试。确认 10 单，正式失败（64%） | `stage42-dw-snapshot.sha256.json`、`stage42-dw-final.png` |
| 4-2 芭菲签牌超时后成形 | DX 超时原帧未通过成品判定，退出帧和后续普通营业帧通过原判定；未补按。确认 4 单，正式失败（23%） | `stage42-dx-snapshot.sha256.json`、`stage42-dx-final.png`、`stage42-dx-continuous-missing-chapter3-auto-sign-parfait.png` |
| 4-2 三球占台与签牌复查对照 | DY 首轮核对双三鱼盘、双芭菲与六件单；后续三球占制作台。签牌复查未命中，确认 8 单，正式失败（主营业额读到 5,700） | `stage42-dy-snapshot.sha256.json`、`stage42-dy-final.png`、`stage42-dy-chapter3-attempt-last.png` |
| 4-2 末段六件整单与短组合时间核对 | DZ 约剩 7.2 秒核对六件单完成；之后一芭菲加双豆腐有料但无成品，未证实能在 6.9 秒内完成。确认 11 单，正式结算 8,020/10,000 | `stage42-dz-snapshot.sha256.json`、`stage42-dz-final.png`、`stage42-dz-stage34-explore-card-22-seat-4.png` |
| 4-2 制作台芭菲跨狂热后完成整单 | EA 约剩 47.6 秒确认派送制作台芭菲，约剩 31.3 秒同席六件单清零；第二轮狂热于约剩 7.9 秒触发。确认 10 单，正式结算目标栏 6,610/10,000 | `stage42-ea-snapshot.sha256.json`、`stage42-ea-final.png`、`stage42-ea-stage34-explore-carry-six-s2-a2-dispatch.png` |
| 4-2 第二轮狂热末段余单 | EB 第二轮约剩 6.4 秒触发，约剩 2.7 秒派出一张三件单的芭菲，未交齐余下双鱼。确认 12 单，正式结算 8,600/10,000 | `stage42-eb-snapshot.sha256.json`、`stage42-eb-final.png` |
| 4-2 六件单跨租约与烤炉余额复查 | EC 在新租约核对并交齐六件单末份芭菲，共确认 11 单，正式失败（67%，主营业额读到 6,760）。返回后赶稿仍 80%，店铺余额仍约 10,142，低于烤炉所需的 12,999 | `stage42-ec-snapshot.sha256.json`、`stage42-ec-final.png`、`stage42-ec-shop.png` |
| 4-2 从主页入场与标准重试 | ED 从 10,000 目标准备页进入，执行器未能在开局窗口建立时基，未发送出餐输入；正式结算 0/10,000。早一张只读帧可复读 142 秒，不用于给后续帧授时 | `stage42-ed-snapshot.sha256.json`、`stage42-ed-final.png`、`stage42-ed-visit-review.png` |
| 4-2 双狂热与末件空席 | EE 从标准重试页核对开场 148.2 秒。两轮约剩 86.9、25.6 秒触发，确认 10 单；第二轮后末豆腐仅确认空席。正式失败，目标栏裁图读到约 7,600，未可靠复读主营业额 | `stage42-ee-snapshot.sha256.json`、`stage42-ee-final.png` |
| 4-2 六件单与末段狂热 | EF 核对 10 单，正式结算 6,930/10,000。首轮狂热未确认出餐，后续用制作台芭菲完成短单；第二轮约剩 4.9 秒触发，未确认额外整单 | `stage42-ef-snapshot.sha256.json`、`stage42-ef-final.png` |
| 4-2 普通散鱼所选格确认 | EG 使用所选烤位证据核对两张普通六件单的双鱼扣减；确认 10 单、正式失败 63%，两处营业额 OCR 不一致。未验证提分 | `stage42-eg-snapshot.sha256.json`、`stage42-eg-final.png`、`stage42-eg.log` |
| 4-2 狂热与换租约保留整单 | EH 在两轮狂热间核对多张六件单，确认 11 单，正式结算 7,930/10,000。末鱼仅确认空席，没有补拖或计单 | `stage42-eh-snapshot.sha256.json`、`stage42-eh-final.png` |
| 4-2 双三豆腐保留盘与第二轮双芭菲 | EI 分别从右备餐位、制作台核对同席双三豆腐；第二轮狂热确认双芭菲整单。确认 13 单，正式结算 9,290/10,000；末豆腐空席未计 | `stage42-ei-snapshot.sha256.json`、`stage42-ei-final.png`、`stage42-ei.log` |
| 4-2 中间备餐位三鱼盘漏选 | EJ 确认 10 单、正式失败，稳定主营业额读到 7,250。狂热后同席还欠一盘，原帧显示中间位置有三鱼盘；添加该位置后，4 张同一时点原帧离线可选。未据此认定实机交付或提分 | `stage42-ej-snapshot.sha256.json`、`stage42-ej-retry-stable.png`、`stage42-ej-stage34-explore-card-11-seat-2.png` |
| 4-2 末段首次舀冰门槛 | EK 确认 10 单，正式结算 6,090/10,000。约剩 8.2 秒未通过空台检查，未发首次舀冰；中间三鱼盘未核对送达 | `stage42-ek-snapshot.sha256.json`、`stage42-ek-final.png`、`stage42-ek-continuous-missing-chapter3-scoop-fresh-scene.png` |
| 4-2 末段芭菲和鱼 | EL 在约剩 1.7 秒以所选鱼位核对末鱼、交齐芭菲＋鱼，确认共 12 单。正式失败，主营业额读到 7,250；中间三鱼盘未核对送达 | `stage42-el-snapshot.sha256.json`、`stage42-el-final.png` |
| 4-2 狂热中间三鱼盘与末段两单 | EM 第二轮狂热从中间备餐位核对单份三鱼盘清零，不代表普通营业中间盘交付。末鱼仅空席未计，回普通营业续上两张整单。确认 13 单，正式失败 88%，主营业额读到 8,870 | `stage42-em-snapshot.sha256.json`、`stage42-em-final.png`、`stage42-em.log` |
| 4-2 六件单末段清零与三鱼盘余项 | EN 回普通营业后核对一张六件单，约剩 10.3 秒清零。另席叠盘拖后一度仅见空席，随后恢复三鱼盘余项，不补计。确认 12 单，正式失败，营业额裁图读到约 7,900 | `stage42-en-snapshot.sha256.json`、`stage42-en-final.png`、`stage42-en.log` |
| 4-2 双鱼余单换单取证 | EO 只在一次符合条件的换单中留已有帧，不改变排序或扣件核验。八项离线对照通过，本局未命中。首轮狂热核对六件整单，第二轮未确认新增整单。确认 11 单，正式结算 6,650/10,000 | `stage42-eo-snapshot.sha256.json`、`stage42-eo-final.png`、`stage42-eo.log` |
| 4-2 六件单末份芭菲延迟确认 | EP 末份只拖一次，约剩 3.6 秒以延迟帧核对整单清零。确认 9 单，未命中换单留帧，正式失败 62%，目标栏裁图读到 6,220/10,000 | `stage42-ep-snapshot.sha256.json`、`stage42-ep-final.png`、`stage42-ep.log` |
| 4-2 狂热散鱼余项与普通末单 | EQ 狂热六件单的首鱼只确认余项、未确认源位；隔离该格后从另一格确认末鱼。约剩 2.9 秒核对芭菲＋双豆腐清零。确认 10 单，正式结算 7,580/10,000 | `stage42-eq-snapshot.sha256.json`、`stage42-eq-final.png`、`stage42-eq.log` |
| 4-2 双鱼来源歧义与狂热组合单 | ER 两笔普通双鱼只见余项，未通过所选烤位确认，不补拖。狂热核对六件单和三鱼盘＋三豆腐。确认 7 单，正式结算 6,680/10,000 | `stage42-er-snapshot.sha256.json`、`stage42-er-final.png`、`stage42-er.log` |
| 4-2 普通营业中间三鱼盘实机送达 | ES 首份在狂热内核对 `2→1`，回普通营业后约剩 57.7 秒从中间备餐位核对同席 `1→0`。确认 12 单，正式结算 8,750/10,000；不推断提分 | `stage42-es-snapshot.sha256.json`、`stage42-es-final.png`、`stage42-es.log` |
| 4-2 双三鱼盘及末段四件单 | ET 核对双三鱼盘、两张六件单及约剩 8.3 秒交齐的四件单。确认 11 单，正式失败 84%，主营业额读到 8,470，目标栏 OCR 不一致 | `stage42-et-snapshot.sha256.json`、`stage42-et-final.png`、`stage42-et.log` |
| 4-2 制作台芭菲与末段六件单 | EU 从制作台芭菲续送并跨租约清单；另一张六件单约剩 8.1 秒确认清零。确认 9 单，正式失败，目标栏裁图读到 7,530/10,000 | `stage42-eu-snapshot.sha256.json`、`stage42-eu-final.png`、`stage42-eu.log` |
| 3-4 新菜与双鱼 | 叠盘、豆腐冰淇淋均有原订单单件扣减证据；双鱼已核对 `2→1→0`；双份豆腐冰淇淋尚未核对连续两次扣减 | `stage34-stack-delivered-before.png` / `stage34-stack-delivered-after.png`；`stage34-mixed-delivered-before.png` / `stage34-mixed-delivered-after.png`；`stage34-o.log` |
| 3-4 单豆腐落盘 | AB 在剩约 45 秒时先核对单豆腐盘稳定，再取球，确认成品与原单 `1→0`；该轮结算未过 | `stage34-z-scoop-gate.png`；`stage34-z-last.png`；`stage34-ab.log`；`stage34-ab-final.png` |
| 3-4「球球球」 | AC 核对制作，AF 两次核对单份交付 `1→0` 与空盘，AQ 再核对一份 | `stage34-ac-scoops-ready.png`；`stage34-af-stage34-scoops-delivered-before.png` / `stage34-af-stage34-scoops-delivered-after.png`；`stage34-aq-stage34-scoops-3.png`；`stage34-aq.log` |
| 3-4 组合筛选与入账 | AU 实机识别「叠盘＋球球球」，鱼未就绪或预计耗时超过耐心而未开做。一次末件豆腐后到下一输入前未见营业额增加；另一笔受上一单入账延迟影响，不作归因。正式结算 4,119/6,000 | `stage34-au-final.png`；`stage34-au.log`；`stage34-au-score/snapshot.sha256.json` |
| 3-4 叠盘＋三球 | AV 同一顾客先收叠盘，再收三球；逐件核对 `2→1→0` 与每次空盘。整关仍未通过；双份豆腐冰淇淋仍缺整单证据 | `stage34-av.log`；`supervised-stage34-rev-av/snapshot.sha256.json` |
| 3-4 四格烤位 | AV 开局一帧四格通过散鱼熟色检查，但四格均无 `Q` 就绪信号；之后第 3 格出现信号。第 4 格拖送中仅见部分原卡扣件，未确认所选格消耗；无证据表明后两格不能用。AW 不强制右侧取鱼，正式失败结算 5,437/6,000，核对 17 单 | `stage34-av.log`；`stage34-aw-final.png`；`stage34-aw.log`；`supervised-stage34-rev-aw/snapshot.sha256.json` |
| 3-4 耐心连续性试验 | AX 核对 14 单，正式失败结算 5,438/6,000；五笔末件豆腐离席未确认。余单超出耐心后跳过的分支只经离线检查，本轮未触发 | `stage34-ax-final.png`；`stage34-ax.log`；`supervised-stage34-rev-ax/snapshot.sha256.json` |
| 3-4 四格轮换实测 | AY 四格都拖过；第 1、2、3 格各有独立原卡扣件与所选格变化证据。第 4 格拖后只见第 1 格变化、随后离席，来源未证实；另一次拖第 2 格也只见第 1 格变化。核对 10 单，正式失败结算 4,650/6,000 | `stage34-ay.log`；`stage34-ay-final.png`；`supervised-stage34-rev-ay/snapshot.sha256.json` |
| 3-4 漏单识别修复 | AZ 原帧复核叠盘＋豆腐冰淇淋、独立三鱼盘、三球＋三鱼盘和双鱼负例；实机识别到叠盘＋豆腐冰淇淋但预计耐心不足，未开做。未触发三鱼盘制作。核对 10 单，正式失败结算 4,822/6,000（80%） | `stage34-as-stage34-scoops-1.png`；`stage34-aj-chapter3-order-confirmed-6.png`；`stage34-ak-chapter3-uncertain-fish-after.png`；`stage34-az-final.png`；`stage34-az.log`；`supervised-stage34-rev-az/snapshot.sha256.json` |
| 3-4 逐图标计数与补冰 | BA 原帧补认双份球球球和多种混合卡。实机在冰转移时存芭菲，随后核对一份球球球 `1→0`；第二份成品拖后未确认，不补拖。核对 12 单，正式失败结算 5,265/6,000；未验证三鱼盘成品 | `stage34-ac-scoop-1.png`；`stage34-aa-last.png`；`stage34-ba.log`；`stage34-ba-final.png`；`supervised-stage34-rev-ba/snapshot.sha256.json` |
| 3-4 叠盘＋三豆腐与三鱼盘开做限制 | BB 沿用 BA 脚本，核对同一顾客收叠盘、三豆腐 `2→1→0`，共确认 15 单，正式失败结算 5,572/6,000。末段单份三鱼盘剩约 6.5 秒时入选，但未满足 7.35 秒的制作入口预留，未发送 `Q`；成品和交付仍未验证 | `stage34-bb.log`；`stage34-bb-final.png`；`supervised-stage34-rev-bb/snapshot.sha256.json` |
| 3-4 同版复测 | BC 确认 10 单，正式失败结算 4,194/6,000（69%）。一笔散鱼的原卡扣件已出现，但所选烤位消耗未确认；两笔末件豆腐离席未确认，均不补拖。未复现 BB 的三鱼盘入口卡点 | `stage34-bc-final.png`；`stage34-bc-score-detail.png`；`stage34-bc.log`；`supervised-stage34-rev-bc/snapshot.sha256.json` |
| 3-4 新菜探索 | BD 按耐心尝试可执行的下一步，不用整单估时拦单。第三席三鱼盘 `Q→Q→Q`，三次落盘和白巧牌已核验，取样后停手，未交付。留存两张左席空读帧；正式失败结算 562/6,000，确认 2 单 | `stage34-bd-stage34-three-fish-review.png`；`stage34-bd-stage34-explore-card-01-seat-1.png`；`stage34-bd-stage34-explore-card-02-seat-1.png`；`stage34-bd.log`；`stage34-bd-final.png`；`supervised-stage34-rev-bd/snapshot.sha256.json` |
| 3-4 三鱼盘交付准备 | BE 接入 BD 成品样本，离线核对单次拖送与原卡扣件、空盘检查。实机确认「球球球＋三豆腐」`2→1→0`；三鱼盘到单时台面被第二份未送出的豆腐冰淇淋占用，未开做、未发拖动。正式失败结算 4,337/6,000，确认 10 单 | `stage34-be-stage34-explore-card-13-seat-3.png`；`stage34-be.log`；`stage34-be-final.png`；`supervised-stage34-rev-be/snapshot.sha256.json` |
| 3-4 三鱼盘实机交付 | BF 同一左席先送豆腐冰淇淋、再送三鱼盘，从两件扣到清零；三鱼盘只拖一次且核对空盘。后段另一笔三豆腐已拖、原卡直接变空未确认，实跑版停手。正式失败结算 2,840/6,000，确认 8 单 | `stage34-bf-stage34-three-fish-delivered-before.png`；`stage34-bf-stage34-three-fish-delivered-after.png`；`stage34-bf.log`；`stage34-bf-final.png`；`supervised-stage34-rev-bf/snapshot.sha256.json` |
| 3-4 制作台空盘与拖送复核 | BG 从活动主页回到 6,000 确认页，开始一局。备餐入库后确认制作台空盘；两笔暂缓拖送的三豆腐恢复且扣单，未因拖动确认失败提前停手。末段补冰后时间不足未发取球。确认 9 单，正式失败结算 5,317/6,000 | `stage34-bg-return.png`；`stage34-bg-confirm.png`；`stage34-bg.log`；`stage34-bg-final.png`；`supervised-stage34-rev-bg/snapshot.sha256.json` |
| 3-4 主动补冰 | BH 两次确认空冰槽后主动搅拌。第二次松键后约 0.26 秒在无可取冰时发起散豆腐拖送，约 1.29 秒确认原单扣件；之后确认有冰才做剩余芭菲。未留存扣件同帧冰槽及首个到货帧。三笔成品离席未核实扣件，不计单、不补拖；确认 11 单，正式失败结算 4,862/6,000 | `stage34-bh.log`；`stage34-bh-stage34-explore-s0-a18-plated-vacant-before.png`；`stage34-bh-stage34-explore-s0-a18-plated-vacant-after.png`；`stage34-bh-final.png`；`supervised-stage34-rev-bh/snapshot.sha256.json` |
| 3-4 叠盘与整单计分 | BI 以 `E→Q→E` 做成并交付三份单点叠盘。未读到含叠盘的多件单，未验证双叠盘能在同单内交齐。「球球球＋三豆腐」首件扣减和末件拖前 HUD 均为 600，清单后、下一次送餐前为 1,155。确认 11 单，正式失败结算 5,131/6,000 | `stage34-bi.log`；`stage34-bi-stage34-combo-s0-a18-g0-scoops-after.png`；`stage34-bi-score/snapshot.sha256.json`；`stage34-bi-final.png`；`supervised-stage34-rev-bi/snapshot.sha256.json` |
| 3-4 叠盘组合实机交齐 | BJ 沿用 BI 版本，「叠盘＋豆腐冰淇淋」以 `E→Q→E` 开做并确认同单 `2→1→0`，首件扣减后至末件拖前 HUD 仍为 300；未核定本单加分。另确认双豆腐冰淇淋交齐。未读到双叠盘，确认 11 单，正式失败结算 4,987/6,000 | `stage34-bj.log`；`stage34-bj-stage34-combo-s0-a14-g0-fish-stack-after.png`；`stage34-bj-stage34-combo-s1-a33-g0-tofu-scoop-after.png`；`stage34-bj-score/snapshot.sha256.json`；`stage34-bj-final.png`；`supervised-stage34-rev-bj/snapshot.sha256.json` |
| 3-4 叠盘 Q 复查 | BJ 左席「三豆腐＋叠盘」有熟鱼、无 `Q` 时先做了三豆腐。BK 空盘只读等 `Q`，右席约 0.77 秒确认就绪后开做并清单；最左席先做叠盘但拖后卡片一度读空，不能确认扣件。确认 12 单，正式失败结算 5,362/6,000 | `stage34-bj-stage34-explore-card-06-seat-1.png`；`stage34-bk.log`；`stage34-bk-stage34-explore-s1-a19-g3-stack-q-wait.png`；`stage34-bk-stage34-explore-s1-a19-g3-stack-q-ready.png`；`stage34-bk-final.png`；`supervised-stage34-rev-bk/snapshot.sha256.json` |
| 3-4 四格补货计时与停手 | BL 散鱼五次均选第 3 格，第 4 格可用但未轮到；独立确认取用第 1–4 格为 `2/2/0/0`。最后一笔原卡两鱼变一鱼，选中格未确认消耗，复查帧又未过营业校验，未重发。第 2 格一次较密采样约 12.59 秒，不代表四格固定时间。确认 4 单，正式失败结算 2,989/6,000 | `stage34-bl.log`；`stage34-bl-continuous-missing-chapter3-served-fish.png`；`stage34-bl-final.png`；`supervised-stage34-rev-bl/snapshot.sha256.json` |
| 3-4 四格轮换修订 | BM 按散鱼已发次数轮换、分开核对订单扣件与选中格消耗，BL 原帧回归通过。实机先以 `E→Q→E` 完成一份叠盘，仅确认 `Q` 用第 1 格。随后左侧备餐芭菲拖后原卡未扣件且备餐位仍显示有盘，停手未重拖。本局未发送散鱼拖动，未实机验证第 3、4 格轮换。正式失败结算 300/6,000 | `stage34-bm.log`；`stage34-bm-chapter3-uncertain-parfait-after.png`；`stage34-bm-final.png`；`supervised-stage34-rev-bm/snapshot.sha256.json` |
| 3-4 四格专项实测与第 4 格复核 | BN 散鱼发送 `2/2/3/2`，确认所选格取用 `2/2/1/0`，含 `Q` 为 `3/4/2/0`。第 4 格两笔拖送中，分别见第 3 格变空后同卡扣鱼，以及第 1 格变化后离席；第 4 格在所有留存帧中仍获熟鱼判定，原拖点位于鱼身内。第三次三鱼盘 `Q` 发键前闪光未复现，未发键。确认 7 单，正式失败结算 3,692/6,000 | `stage34-bn.log`；`stage34-bn-stage34-fish-s0-a17-slot4-observed-1.png`；`stage34-bn-stage34-fish-s1-a22-slot4-observed-1.png`；`stage34-bn-continuous-missing-chapter3-three-fish-fresh-ready.png`；`stage34-bn-final.png`；`supervised-stage34-rev-bn/snapshot.sha256.json` |
| 3-4 重启恢复与第 4 格直拖 | BO 恢复隔离 Gamer2 解码后，从 6,000 分确认页开一局。第 4 格是唯一熟鱼格、无 `Q` 信号时直拖一次，先见该格变空，再见未熟鱼和同卡两鱼减为一鱼；约 12.41 秒后重新观测到熟鱼。四格散鱼发送 `1/2/1/1`，所选格取用确认 `1/1/0/1`；含 `Q` 为 `4/2/1/1`。确认 4 单，正式失败结算 2,646/6,000 | `stage34-bo-preflight.png`；`stage34-bo-stage34-fish-s1-a1-slot4-observed-1.png`；`stage34-bo-stage34-fish-s1-a1-slot4-observed-2.png`；`stage34-bo.log`；`stage34-bo-final.png`；`supervised-stage34-rev-bo/snapshot.sha256.json` |
| 3-4 耐心优先复测 | BP 关闭四格专项，按资源与预算筛整单，再按耐心排序。同卡先三鱼盘、后叠盘，核实 `2→1→0`，约 9.7 秒交齐。确认 15 单，正式失败结算 5,745/6,000，低于 AP 的 5,917 | `stage34-bp-stage34-three-fish-delivered-after.png`；`stage34-bp.log`；`stage34-bp-final.png`；`supervised-stage34-rev-bp/snapshot.sha256.json` |
| 3-4 连续耐心优先复测 | BQ、BR 沿用 BP 的整单筛选，分别确认 11、13 单，正式失败结算 4,500/6,000、5,302/6,000。BR 末段约剩 7 秒时识别双豆腐冰淇淋，整单估时超出营业时间而未开做 | `stage34-bq-final.png`；`stage34-bq.log`；`stage34-br-final.png`；`stage34-br.log`；`supervised-stage34-rev-bq/snapshot.sha256.json`；`supervised-stage34-rev-br/snapshot.sha256.json` |
| 3-4 单件贪心试验 | BS 不用耐心估时排序或拒单，核实「芭菲＋豆腐＋鱼」逐件清零。尾段三球受补冰延迟，原卡拖送未发；剩约 8.3 秒在另一张三球单发一次，未确认扣件、不补拖。核实 14 单，正式失败结算 5,182/6,000 | `stage34-bs-stage34-explore-card-06-seat-1.png`；`stage34-bs-chapter3-uncertain-scoops-after.png`；`stage34-bs.log`；`stage34-bs-final.png`；`supervised-stage34-rev-bs/snapshot.sha256.json` |
| 3-4 短单与鱼单优先 | BT 不按耐心估时排单，核实交齐 15 单、其中 10 单含鱼；三鱼盘三次 `Q` 核对第 1、3、4 格变化和落盘。未开做三球或豆腐冰淇淋；最后一张四件单在约剩 2.7 秒清零。正式失败结算 5,796/6,000 | `stage34-bt.log`；`stage34-bt-stage34-three-fish-delivered-after.png`；`stage34-bt-final.png`；`supervised-stage34-rev-bt/snapshot.sha256.json` |
| 3-4 鱼单优先复测与冰量估时 | BU 同配置确认 13 单，结算 4,987/6,000。BV 以冰量记账估整单，三球仍须画面确认，确认 13 单、结算 4,732/6,000。BV 末段一份可交芭菲入库后又从备餐位送回同席，确有一次入库往返；未核实该往返对分数的影响 | `stage34-bu-final.png`；`stage34-bv-final.png`；`stage34-bv.log`；`stage34-bv-stage34-explore-s2-a30-plated-held.png`；`supervised-stage34-rev-bu/snapshot.sha256.json`；`supervised-stage34-rev-bv/snapshot.sha256.json` |
| 3-4 开局备餐与暂缓复核 | BW 开局制作并存放一份芭菲；三次单芭菲因勾记变化暂缓，两份回到原席、一份改送其他有效卡。确认 12 单，正式失败结算 4,882/6,000，不推断备餐提分 | `stage34-bw-opening-stock-before.png`；`stage34-bw-stage34-explore-card-00-seat-2.png`；`stage34-bw.log`；`stage34-bw-final.png`；`supervised-stage34-rev-bw/snapshot.sha256.json` |
| 3-4 单芭菲勾记复核 | BX 在剩约 13 秒时以两帧核对同席单芭菲卡及完整成品，再送一次，原席清零并计第 12 单。正式失败结算 4,575/6,000；未确认的散鱼拖拽不重发 | `stage34-bx.log`；`stage34-bx-final.png`；`supervised-stage34-rev-bx/snapshot.sha256.json` |
| 3-4 订单取证延后写盘 | BY 营业中留存订单原帧、输入释放后写盘，保留发送前复查。末段核实单点三鱼盘及双芭菲＋双豆腐，确认 14 单，正式失败结算 5,175/6,000 | `stage34-by.log`；`stage34-by-final.png`；`stage34-by-stage34-three-fish-delivered-after.png`；`supervised-stage34-rev-by/snapshot.sha256.json` |
| 3-4 同卡先交现成芭菲 | BZ 核实一张四件单先交备餐芭菲，再交鱼、豆腐和现做芭菲；末单在约剩 1.3 秒清零。确认 16 单，正式失败结算 5,490/6,000 | `stage34-bz.log`；`stage34-bz-final.png`；`supervised-stage34-rev-bz/snapshot.sha256.json` |
| 3-4 到冰重排 | CA 在选单复查首次看到在途冰已到，重新比较席位，先交齐仅余一芭菲的原卡。双三球只确认第一份。确认 10 单，正式失败结算 4,006/6,000 | `stage34-ca.log`；`stage34-ca-final.png`；`supervised-stage34-rev-ca/snapshot.sha256.json` |
| 3-4 多件慢菜开做筛选 | CB 未开做双三球，多件卡仍允许已成菜和配菜；核实补冰转移期间交齐单点三鱼盘，末段清掉单点豆腐冰淇淋。确认 12 单，正式失败结算 4,359/6,000 | `stage34-cb.log`；`stage34-cb-final.png`；`supervised-stage34-rev-cb/snapshot.sha256.json` |
| 3-4 单点叠盘加权 | CC 仅给库存、`Q` 和预算均满足的单点叠盘加权，确认开局两份；末段三豆腐拖后不明而停手。确认 11 单，正式失败结算 4,127/6,000 | `stage34-cc.log`；`stage34-cc-final.png`；`supervised-stage34-rev-cc/snapshot.sha256.json` |
| 3-4 缺料组合与备餐筛选 | CD 挡住缺料多件卡的新制盘菜，隔离席不参与第二份备餐判定。末段约剩 6.2 秒交齐四件单，确认 14 单，正式失败结算 5,248/6,000 | `stage34-cd.log`；`stage34-cd-final.png`；`supervised-stage34-rev-cd/snapshot.sha256.json` |
| 3-4 末件先于补冰试跑 | CE 新增同卡已核实的散菜末件优先，本局未触发。末段约剩 2.7 秒交齐四件鱼单，确认 15 单，正式失败结算 5,497/6,000 | `stage34-ce.log`；`stage34-ce-final.png`；`supervised-stage34-rev-ce/snapshot.sha256.json` |
| 3-4 散鱼余单复核 | CF 的双帧复核仅有离线样例。本局确认 14 单，人工读图为 5,451/6,000 | `stage34-cf.log`、`stage34-cf-final.png`、`supervised-stage34-rev-cf/snapshot.sha256.json` |
| 3-4 工作台空置复核 | CG 确认 9 单，结算 3,258/6,000。延长复核未触发。低耐心订单制作的三球在约 54 秒后才用于另一单 | `stage34-cg.log`、`stage34-cg-final.png`、`supervised-stage34-rev-cg/snapshot.sha256.json` |
| 3-4 三球制作时机 | CH 用顾客的预计耐心筛选新做三球的机会。确认 12 单，官方营业额 4,530/6,000 | `stage34-ch.log`、`stage34-ch-final.png`、`supervised-stage34-rev-ch/snapshot.sha256.json` |
| 3-4 盘菜制作时机和画面中断 | CI 确认 10 单，画面停在剩余 25 秒。恢复隔离连接后核实官方营业额 3,580/6,000 | `stage34-ci.log`、`stage34-ci-interruption/snapshot.sha256.json`、`stage34-ci-final.png`、`supervised-stage34-rev-ci/snapshot.sha256.json` |
| 3-4 补冰后的末件芭菲 | CJ 的预留条件通过九项离线检查，本局未触发。散鱼拖后双帧复核出芭菲余单并交齐。确认 12 单，官方营业额 4,672/6,000 | `stage34-cj.log`、`stage34-cj-final.png`、`supervised-stage34-rev-cj/snapshot.sha256.json` |
| 3-4 双盘订单的耐心预算 | CK 在制作首份盘菜前检查整单能否赶上顾客离席。确认 14 单，官方营业额 5,219/6,000。末件芭菲拖后工作台状态待核 | `stage34-ck.log`、`stage34-ck-final.png`、`supervised-stage34-rev-ck/snapshot.sha256.json` |
| 3-4 空盘复核 | CJ、CK 的交付后原图均为空蓝盘。CL 增加整盘图像复核，4 张空盘和 31 张有食材的盘面通过离线检查。实跑确认 13 单，营业额 4,829/6,000 | `stage34-cl-final.png`、`stage34-cl.log`、`supervised-stage34-rev-cl/snapshot.sha256.json` |
| 3-4 两桌出餐顺序 | CM 在剩余 3.6 秒时确认第 14 单，结算 5,069/6,000。日志未记录两桌比较改变优先级 | `stage34-cm-final.png`、`stage34-cm.log`、`supervised-stage34-rev-cm/snapshot.sha256.json`、`stage34-cm-score/snapshot.sha256.json` |
| 3-4 补冰预留 | CN 的耐心排序初选 2 号桌，补冰后优先给只差一份芭菲的 3 号桌。该桌在剩余 29.3 秒时清单。第 12 单在剩余 3.8 秒时完成，结算 4,889/6,000 | `stage34-cn-final.png`、`stage34-cn.log`、`supervised-stage34-rev-cn/snapshot.sha256.json`、`stage34-cn-score/snapshot.sha256.json` |
| 3-4 订单识别耗时 | CO 去除三种菜品的重复匹配。64 帧中 256 个桌位的耐心与交付标记一致。实跑确认 17 单，末桌四件套餐在剩余 2.5 秒时交齐，结算 5,811/6,000 | `stage34-co-final.png`、`stage34-co.log`、`supervised-stage34-rev-co/snapshot.sha256.json`、`stage34-co-score/snapshot.sha256.json` |
| 3-4 余冰估时 | CP 按已观察到的补冰与取用次数估算双芭菲套餐耗时。实跑确认 14 单，最后一桌在剩余 4.6 秒时还差一份芭菲。结算 5,055/6,000 | `stage34-cp-final.png`、`stage34-cp.log`、`supervised-stage34-rev-cp/snapshot.sha256.json`、`stage34-cp-score/snapshot.sha256.json` |
| 3-4 开场预做鱼叠 | CQ 在首单后的空档做好第二份鱼叠，第二桌选单后 1.31 秒交齐。实跑确认 16 单，结算 5,346/6,000 | `stage34-cq-final.png`、`stage34-cq.log`、`supervised-stage34-rev-cq/snapshot.sha256.json`、`stage34-cq-score/snapshot.sha256.json` |
| 3-4 散鱼收尾 | CR 第三桌用散鱼交齐套餐，确认耗时 0.88 秒。全局确认 12 单，结算 4,844/6,000 | `stage34-cr-final.png`、`stage34-cr.log`、`supervised-stage34-rev-cr/snapshot.sha256.json`、`stage34-cr-score/snapshot.sha256.json` |
| 3-4 鱼叠耗时 | CS 按本局已完成的鱼叠估算制作时间。确认 14 单，结算 5,586/6,000 | `stage34-cs-final.png`、`stage34-cs.log`、`supervised-stage34-rev-cs/snapshot.sha256.json`、`stage34-cs-score/snapshot.sha256.json` |
| 3-4 空场预做占台 | CT 预做的第二份鱼叠长期占用工作台，后续芭菲套餐无法交齐。仅确认首单，结算 300/6,000，已撤回空场备鱼叠 | `stage34-ct-final.png`、`stage34-ct.log`、`supervised-stage34-rev-ct/snapshot.sha256.json`、`stage34-ct-score/snapshot.sha256.json` |
| 3-4 双盘补货 | CU 用 7.59 秒交齐同卡的鱼叠和三豆腐。确认 11 单，结算 5,415/6,000 | `stage34-cu-final.png`、`stage34-cu.log`、`supervised-stage34-rev-cu/snapshot.sha256.json`、`stage34-cu-score/snapshot.sha256.json` |
| 3-4 双芭菲套餐 | CV 对配菜充足的双芭菲套餐先使用现有冰。确认 15 单，结算 5,503/6,000 | `stage34-cv-final.png`、`stage34-cv.log`、`supervised-stage34-rev-cv/snapshot.sha256.json`、`stage34-cv-score/snapshot.sha256.json` |
| 3-4 单座交付核对 | CW 在交付后只解码目标座位，选单时仍读四座。确认 14 单，最后一单完成时剩 1.0 秒。结算 5,415/6,000 | `stage34-cw-final.png`、`stage34-cw.log`、`supervised-stage34-rev-cw/snapshot.sha256.json`、`stage34-cw-score/snapshot.sha256.json` |
| 3-4 双芭菲补冰时间 | CX 为缺冰的普通双芭菲单预留制作和搅拌时间。确认 12 单，末桌交了两份配菜，还欠两份芭菲。结算 5,002/6,000 | `stage34-cx-final.png`、`stage34-cx.log`、`supervised-stage34-rev-cx/snapshot.sha256.json`、`stage34-cx-score/snapshot.sha256.json` |
| 3-4 成品标与画面中断 | CY 有一份芭菲在末次水果确认帧上已齐备。确认 11 单后画面停在 0:59，恢复隔离连接后读取结算 3,715/6,000 | `stage34-cy-interruption/snapshot.sha256.json`、`stage34-cy-final.png`、`stage34-cy.log`、`supervised-stage34-rev-cy/snapshot.sha256.json` |
| 3-4 拖送中途画面 | CZ 在目标座位读卡后发出芭菲拖动。拖后原卡四件仍在，工作台未恢复空蓝盘，停手时已确认 3 单。结算 1,094/6,000 | `stage34-cz-final.png`、`stage34-cz-chapter3-uncertain-parfait-after.png`、`supervised-stage34-rev-cz/snapshot.sha256.json` |
| 3-4 三鱼盘取料 | DA 首单入账 300。下一桌的三鱼盘落第一条鱼后，第二条的 `Q` 就绪信号未能复核。结算 300/6,000。商店显示冰淇淋机升级需 8,888，余额 6,023 | `stage34-da-final.png`、`stage34-da.log`、`stage34-da-shop.png`、`supervised-stage34-rev-da/snapshot.sha256.json` |
| 3-4 三鱼盘与普通套餐选单 | DB 使用开店入口，确认 17 单，第 17 单在剩余 6.4 秒时交齐。结算 5,586/6,000 | `stage34-db-final.png`、`stage34-db.log`、`supervised-stage34-rev-db/snapshot.sha256.json` |
| 3-4 双鱼叠备料估算 | DC 确认 15 单，正式结算 5,362/6,000。最后交齐一份鱼叠，本局双鱼叠整单仍待验证 | `stage34-dc-final.png`、`stage34-dc.log`、`supervised-stage34-rev-dc/snapshot.sha256.json`、`stage34-dc-score/snapshot.sha256.json` |
| 3-4 芭菲第一勺 | DD 缩短第一勺前的复查等待，15 次制作平均 2.30 秒。确认 12 单，结算 4,942/6,000 | `stage34-dd-final.png`、`stage34-dd.log`、`supervised-stage34-rev-dd/snapshot.sha256.json` |
| 3-4 末件散鱼估时 | DE 的一桌连续两鱼首件耗时 1.84 秒，末件 0.94 秒。全局确认 13 单，结算 4,883/6,000 | `stage34-de-final.png`、`stage34-de.log`、`supervised-stage34-rev-de/snapshot.sha256.json` |
| 3-4 转冰期间登记芭菲余单 | DF 在配菜确认后登记只欠一份芭菲的桌，冰到后优先交齐，随后也交齐被让位的桌。全局确认 16 单，结算 5,428/6,000 | `stage34-df-final.png`、`stage34-df.log`、`supervised-stage34-rev-df/snapshot.sha256.json` |
| 3-4 可交齐订单耐心顺序 | DG 按预计耐心升序选可交齐的订单，末段只选整单。确认 14 单，结算 5,173/6,000 | `stage34-dg-final.png`、`stage34-dg.log`、`supervised-stage34-rev-dg/snapshot.sha256.json` |
| 3-4 三豆腐制作估时 | DH 根据 73 次制作记录更新估时，本局未制作三豆腐。确认 13 单，结算 5,121/6,000 | `stage34-dh-final.png`、`stage34-dh.log`、`supervised-stage34-rev-dh/snapshot.sha256.json` |
| 3-4 三鱼盘加鱼叠 | DI 先交三鱼盘，原单只剩鱼叠。后续 `Q` 未确认取鱼，停手。第 3 桌未交齐，全局确认 2 单，结算 600/6,000 | `stage34-di-final.png`、`stage34-di.log`、`supervised-stage34-rev-di/snapshot.sha256.json` |
| 3-4 鱼叠取料就绪试验 | DJ 取料前的连续两帧检查超时。本局未交付，结算 0/6,000 | `stage34-dj-final.png`、`stage34-dj.log`、`supervised-stage34-rev-dj/snapshot.sha256.json` |
| 3-4 三鱼盘组合备料 | DK 要求备齐整单所需的鱼。实机拒绝双三鱼盘，交齐一份独立三鱼盘和两份三豆腐。确认 12 单，结算 5,026/6,000 | `stage34-dk-final.png`、`stage34-dk.log`、`supervised-stage34-rev-dk/snapshot.sha256.json` |
| 3-4 冰料估算与尾段组合 | DL 在估计剩余 2 秒时交齐鱼叠加豆腐冰淇淋。确认 14 单，结算 5,466/6,000 | `stage34-dl-final.png`、`stage34-dl.log`、`supervised-stage34-rev-dl/snapshot.sha256.json` |
| 3-4 缩短确认重读间隔 | DM 在过渡画面触发场景失配，下一次按键被拦截。确认 2 单，结算 832/6,000 | `stage34-dm-final.png`、`stage34-dm-stage34-gate-blocked.png`、`supervised-stage34-rev-dm/snapshot.sha256.json` |
| 3-4 快轮询场景复核 | DN 的 18 次芭菲制作平均 2.13 秒。确认 15 单，刷新最高正式结算 5,922/6,000，距目标 78 分 | `stage34-dn-final.png`、`stage34-dn.log`、`supervised-stage34-rev-dn/snapshot.sha256.json` |
| 3-4 快轮询复跑 | DO 沿用 DN 的配置，确认 16 单，结算 5,677/6,000 | `stage34-do-final.png`、`stage34-do.log`、`supervised-stage34-rev-do/snapshot.sha256.json` |
| 3-4 已打勾订单卡补读 | DP 在耐心条、卡底和勾记同时可见时补读较暗卡面。离线恢复 DN 双三豆腐订单的第一件扣减。DP 确认 14 单，结算 5,220/6,000 | `stage34-dp-final.png`、`stage34-dp.log`、`supervised-stage34-rev-dp/snapshot.sha256.json` |
| 3-4 关店前单芭菲估时 | DQ 根据当局制作耗时重估单芭菲。确认 14 单，结算 5,249/6,000。鱼叠拖后保留三球余单，普通识别将较暗且无勾的卡面判为空位 | `stage34-dq-final.png`、`stage34-dq.log`、`supervised-stage34-rev-dq/snapshot.sha256.json` |
| 3-4 鱼叠拖后三球余单补读 | DR 用 DQ 原帧离线确认鱼叠扣减与三球余单。本局未触发补读，确认 14 单，结算 5,039/6,000 | `stage34-dr-final.png`、`stage34-dr.log`、`supervised-stage34-rev-dr/snapshot.sha256.json` |

详细运行日志、失败样本及前后帧见同目录 `mcp-kitchen-trial.md`。原始证据保留原位；`supervised-20261130/snapshot.sha256.json` 索引另存的脚本、辅助文件和识别样本。快照不含连接凭据，不是无人值守入口。

退出重进后以新鲜主页和选关状态为准，不能沿用历史进程号、租约、通道代次或旧坐标。没有整项活动通过、无人值守验证或上游 PR 记录。
