# netgd-mgr：NetGD マネージャの Dreamcast 側サーバ

Dreamcast で動く HTTP/1.1 + JSON のサーバ。BBA の直結ケーブル（PC 192.168.10.1 ／ DC 192.168.10.2、ポート 80）で、
PC 側の `tools/netgd`（CLI・GUI・MCP）から SD カードと VMU を操作する。
API の正は **`docs/design/netgd-manager.md`**（参照実装 `tools/netgd/tests/fake_dc.py`）。この README は作りと使い方だけ。

**状態（2026-12-04）：KOS ビルドは警告なしで通る。PC 上のホスト版で単体テストと HTTP テストが通る。実機では何も確かめていない。**

## 起動のしかた

| 形態 | 起動 | できること |
|------|------|------------|
| 単体 | `make cdi`（`.\build.ps1 -Cdi`）で作った `build/sd/netgd-mgr/` の中身を SD の新しいフォルダに置き、GDmenu から起動（下の「単体起動の入れ方」） | HTTP だけ（イメージは `PUT .../data` で送る） |
| dcload | `dc-tool-ip -t 192.168.10.2 -x netgd-mgr.elf` | HTTP だけ（2026-12-04 から）。`/api/info` は `pc_sources: false`、`pc:` の取り込みは `409 no_dcload`（`netgd` の `via="auto"` は HTTP に切り替える）。`POST /api/session/end` の `exit: true` で dc-tool-ip に戻る |

- 網の立ち上げは netgd-menu の `nm_net` 層（`../netgd-menu/src/net_kos.c` と `nm_netup.c` をその場でコンパイル、読むだけ）。IP は固定（`NET_IP`、DHCP を待たない）、dcload のときは dcload の IP。`eth_init()` を 1 回 → 全 netif に IP → `net_init(0)` を別スレッドで時間制限つき（30 秒）→ PC の ARP を 8 秒まで → `fs_dclsocket` は終了の引き渡し（DC00）のためだけ。`net_init` が失敗したら二度目はしない（KOS 2.3 は assert で落ちる）。
  - 2026-12-04 実機：前の上げ方（セーブマネージャ `net.c` と同じ、`net_init` のあと `fs_dclsocket_init`）は dcload の下で「bringing up the BBA ...」のまま止まった（ping は返るが 80 番が開かない。`fs_dclsocket_init()` が PC の ARP で回り続ける、R175）。
  - 各段階は画面の下 3 行（`net: ...`）に出る。dcload のコンソールに出るのは KOS が BBA を取るまで（`NET: DC ... PC ...` あたりまで）。そのあとは画面だけ。
  - KOS が BBA を持っている間は dcload の `/pc/`（同じ BBA で dcload のシステムコール）を使わない。`fs_dclsocket` の `/pc/`（KOS の網の上）は未試験なので使わない（`g_mgr.pc_sources = 0`）。
  - 受付のソケットは `bind`/`listen` の前に `SO_RCVBUF` = 20 KiB（受けたソケットが引き継ぐ。16 KiB の `recv` が窓に入る、R178）。受付は 1 回だけ作って閉じない（KOS 2.3 は受付の受信バッファを解放しない）。
- 画面：版と IP、SD セッションの状態（ARM の残り秒）、最後の要求、許可の確認（**A：許可／B：拒否**）、「Dreamcast をリセットしてください」。**START** で「この起動中は全部許可」（`GDEMU.ini` の書き込みは対象外）。
- 終わりの画面：`POST /api/session/end` の後（と、書いた後にセッションを失ったとき）は画面全体が赤くなり、大きな「RESET THE / DREAMCAST NOW」と「Dreamcast をリセットしてください」を出し続ける（R219 の実機で 1 行の案内に気づかなかったため）。PC がまた ARM すると普通の画面に戻る。VMU の許可待ちの間だけは普通の画面（A／B）。**SD に何も書いていないとき**（`ls`・`df` だけで `end`）は赤くせず、普通の画面の 5 行目に `SD session closed (nothing written, no reset)`（リセット不要。2026-12-05 の実機の指摘）。
- 画面の幅：BIOS フォント 12×24、x = 16 から **1 行 50 文字**（`MGR_UI_COLS`）。決まった文は 50 文字以下、長さが決まらない行（許可の質問・状態の 1 行・G1 の診断）は `mgr_ui_wrap` が空白で折るか `..` で切る。許可の画面は `APPROVAL NEEDED (58 s left):`／質問（2 行まで）／`A: approve    B: deny    (no answer = deny)`。ホスト版は 50 文字を超える描画を数える（`GET /api/test/screen` の `overflow`、テストは 0 を確かめる）。
- 許可の 60 秒は**質問が画面に出ていた時間**で数える（`mgr_approval_prompt` を画面のスレッドが呼ぶたびに足す。1 回に最大 1 秒、時計が戻ったら 0）。出せないまま 300 秒で切る。時間切れの `message` と `GET /api/approvals/{id}` の `shown_ms`・`frames`・`age_ms` に DC の見え方が出る（2026-12-05 の実機：selftag の許可が画面に出ないまま時間切れ。原因はコードからは特定できていない。次の実機でこの数字を見る）。

### 単体起動の入れ方（GDmenu）

1. `.\build.ps1 -Cdi`（または DreamSDK で `make cdi`）。`netgd-mgr.cdi`（`mkdcdisc -N`：データトラックを詰め物で埋めない、約 6 MB）と、SD に写すフォルダ `build/sd/netgd-mgr/`（`netgd-mgr.cdi`・`name.txt`・`NETGD-MGR.TAG`）ができる。
2. SD のルートに空いている番号のフォルダ（例 `/90`）を作り、`build/sd/netgd-mgr/` の 3 つのファイルを入れる。GDmenu の一覧を作り直す道具（GDMenu Card Manager など）を使うなら、それで足してもよい（`NETGD-MGR.TAG` を消さないこと）。
3. GDmenu から「NETGD MANAGER」を起動する。画面に `(standalone)` と IP が出る。

**`NETGD-MGR.TAG` が自分のフォルダの印**：b4 には GDmenu が起動したフォルダを答えるコマンドが無い（`E0 13` INFO・`52 00` VERSION を調べたが無い）ので、単体起動の netgd-mgr は ARM のたびにルート直下のフォルダで `NETGD-MGR.TAG` を探し、見つけたフォルダ（最大 32 個。超えたら変更を全部断る：`self_unknown`）をガード G5（`reason: "self"`）で守る（`/api/info` の `guard.self_folders`）。中身は何でもよい。**目印は普通の書き込みでは作れない**（`reason: "tag"`）。置くのは、カードリーダーで `make cdi` のフォルダを写すか、**PC から `netgd install-mgr --slot N`**（CDI を送り、`POST /api/sd/selftag` で DC が「netgd-mgr の CDI（IP.BIN の題名 `NETGD MANAGER`、または netgd-mgr を Tools メニューから起動する DC TOOLBOX ディスクの `DC TOOLBOX`（2026-12-10、`tools/netgd-menu/README_ja.md`））1 つと `name.txt`・`NETGD.MF` だけのフォルダ」と確かめ、**DC の A** のあとで目印を作る。外すのは `netgd install-mgr --untag /N`、これも A。仕様 §9.3）。探すのはルートを 1 回読むだけ（各フォルダはエントリのクラスタから開く）で、ARM の時間はフォルダ数に比例。置き忘れると守られない（netgd-mgr は RAM で動くので消されても動き続けるが、カードからは無くなる）。dcload の下では守らない（カードから動いていないので、PC から更新できる）。netgd-mgr を入れ替えるときは dcload で起動するか、カードを PC で直接書き換える。

### DC Toolbox のメニューに戻る（Y を 1 秒、2026-12-11）

DC TOOLBOX（`tools/netgd-menu` の `make toolsdisc`）の X →「SD / VMU Manager」で起動したあと、リセットせずに DC Toolbox のメニューへ戻る（`src/mgr_back.c`）。

- 操作：**Y だけを 1 秒押し続ける**（`MGR_BACK_HOLD_MS`）。画面の 15 行目（0 から数えて 14）に `hold Y 1 s: back to the DC Toolbox menu`。Y そのものを一度離したのを見てから数える（`ng_btnguard` に Y だけの状態を渡す。押しっぱなしの Y に A などを足しても「Y を離した」にはならない、Sonnet レビュー 2026-12-11）、他のボタン（A・B・X・START）を一緒に押すと時間を数え直し、ありえないパッドの状態では数えない（離したのを見るところからやり直し）。1 回押し続けて 1 回だけ。
- 断る場合（何も触らず、5 行目に理由）：
  - dcload の下：`dcload mode: no back here (PC: netgd end --exit)`。dc-tool-ip に戻るのは今までどおり PC の `netgd end --exit`（`POST /api/session/end` の `exit: true`）。
  - 許可の質問が出ている（または A のあとで実行中）：`Back refused: answer the question (A / B) first`。
  - ジョブ・イメージのジョブ・**VMU の書き込み**が動いている：`Back refused: an SD job or VMU write is running`。START の「全部許可」中の VMU の書き込みは許可（A）を通らずに HTTP のスレッドでそのまま書くので、書き込みの数を数えて（`mgr_vmu_write_begin`／`end`、g_st の中）断る。「戻る」が始まった後（`leaving`、同じ g_st の中で立てる）は VMU の書き込みを始めない（`503 leaving`）ので、確かめてから始まるまでの隙間も無い（Sonnet レビュー 2026-12-11）。
  - **NetGD と分からない**（純正 GDEMU など）：単体起動の Manager は起動時に `52 00`（GDEMU_VERSION、純正の記録と同じ CDB、`fw_probe_gdemu`）だけを 1 回送る。5.20.0（NetGD）と答えたか、前に `E0 03` VERSION が `OGDM` と答えたときだけ 15 行目に「戻る」を出す。それ以外は 15 行目 `no back here (NetGD not found): RESET to leave`、Y には `Back refused: GDEMU 5.20.5 is not NetGD` と出して**何も送らない**（パッドだけで純正ファームに `E0 03`・`E0 10` が出ていた、R254 の低、段階 0）。起動時に `52 00` に答えが無かったときは、Y のときに SD の鍵の下で `52 00` だけをもう一度送り、NetGD でなければ `Back refused: no NetGD answer to 52 00`。
  - **SD に何か書いた後**（`reset_required`）：`Back refused: SD written, press RESET instead`。NetGD はリセットのあとでないカードを読み直さないので、この場合は今までどおり RESET（GDmenu に戻る）→ GDmenu から DC TOOLBOX を選び直す。
- 戻り方（どれかが失敗したら Manager に残る。理由は 5 行目）：
  1. PC の接続を終わらせる（`mgr_http_quiesce`、3 秒まで）：新しい接続は受けない、開いている接続は答えのあと閉じる、処理中の要求は終わるまで待つ。長い待ち（`GET /api/events` の long poll、`DELETE /api/jobs/{id}` の停止待ち、`POST /api/session/end` の `abort` の待ち）は保留（`http_hold`）を見てすぐ答える（段階 0）。API は `503 leaving`。3 秒で終わらなければ何も触らずに断る（`Back refused: the PC is still busy, try again`）。網を落とすときに、ソケットの呼び出しの途中のスレッドを残さないため（2026-12-11 の追加）。
  2. SD の鍵を取る（5 秒まで）。上の条件をもう一度確かめる。
  3. SD セッションが ARM でなければ ARM（読むだけ。カードを読む道はデバイス 1 しかない）。
  4. `NETGD-MGR.TAG` のフォルダのうち、イメージの IP.BIN の題名が `DC TOOLBOX` のものを探す。**ちょうど 1 つ**でなければ断る（0 個：`no tagged DC TOOLBOX folder`、2 個以上：どれが動いているか分からないので `Back failed: N DC TOOLBOX folders: press RESET`、フォルダの名前はログに。印のフォルダが `MGR_SELF_MAX`（32）を超えると残りが見えないので `Back failed: N tagged folders (max 32)`）。b4 には今のフォルダを答えるコマンドが無く、GDmenu から起動された DC TOOLBOX のメニュー自身も自分のフォルダを知らないので、メニューからの RAM の引き渡しでは足りるものが増えない。だからカードで決める（G5 の印と同じ考え）。そのフォルダの b4 の位置（`52 82 n` の n は「イメージのあるフォルダの何番目か」）を netgd-menu の `nm_fw_position`（`../netgd-menu/src/nm_fwpos.c`、ファームと同じ生のディレクトリの読み方）で求める。
  5. セッションを終える（アンマウント、DISARM。b4 は ARM の間 `52 82` を断る）。INFO でまだ ARM なら、または INFO に答えが無ければ断る（`Back failed: no INFO after the session end`、段階 0）。G1 のバスの保護を確かめ直す。**ここまでの失敗は網を残したまま Manager に戻る。**
  6. **網を落とす**（`mgr_plat_back_netdown` = `nm_net_shutdown`、netgd-menu の tool の起動と `netgd end --exit` と同じ）：KOS の `net_shutdown`（`kernel/net/net_core.c`：網のスレッド、TCP/UDP/ソケット、各 netif の `if_stop`・`if_shutdown` = `broadband_adapter.c` の `bba_if_stop`（受信スレッドを join）と `bba_hw_shutdown`（`RT_RXCONFIG = 0` で受信を止め、G2 の `ASIC_EVT_EXP_PCI` 割り込みを切って外す））。`52 82` の前にするのは、rstgrace の 8 秒の中に遅い処理を入れないため。
  7. `52 82 n`。**断られたら**（CHECK、ディスクは前のまま）網はもう戻せない（KOS 2.3 は 2 回目の `net_init` ができない）ので、5 行目に `Back failed (52 82 n refused): press RESET`、15 行目に `Network off after a failed back: press RESET`、Y はもう効かない（`Network is off: press RESET`）。
  8. 割り込みを止める（`mgr_plat_back_irqoff`：`irq_disable`、始まっている maple の DMA は終わるまで待つ、上限つき）。KOS 9ba0350f の `arch_menu`（`kernel/arch/dreamcast/kernel/init.c`）は `syscall_system_bios_menu`（`hardware/syscalls.c`：BIOS の system ベクタ 0x8C0000E0 へ飛ぶだけ）で、`irq_disable` も `arch_shutdown` もしない。そのままだと BIOS（または GDmenu のフック、R242）が機械を取る間に KOS のタイマー・vblank（maple）の割り込みが KOS の VBR で入りうる。`arch_reboot`・`arch_abort`・`arch_auto_shutdown` も先に `irq_disable` する。この後はロック・ログ・描画をしない。
  9. 再起動（`arch_menu`、netgd-menu の起動と同じ。R245 M1 で動いた道。戻ってきたら `arch_reboot`）。ファームの rstgrace（R242：`52 82` が GOOD のあと 8 秒以内の最初の DC_RSTn は `reset_goto` にしない）で BIOS が DC TOOLBOX のディスクを起動し、メニューが最初から出る。
  - 実機で動いた道（netgd-menu の起動）との違い：網が上がっていたこと（6 で落とす）と、割り込みを止めること（8）だけ。止める処理（`arch_shutdown` など）を増やして道そのものは変えていない。
- 失敗したときのセッション：「戻る」が自分で ARM した（PC がまだ何も頼んでいない idle だった）ときは、DISARM のあと **idle に戻す**（PC の次の SD の要求が今までどおり ARM する。何も書いていないときだけ）。PC が ARM していたセッションは、`52 82` の前に終えるので失敗のあとは `ended`（PC は `409 session_ended` を受けて `POST /api/session/arm` からやり直す）。
- 単体の netgd-mgr（`NETGD MANAGER`）から Y を押しても、カードの DC TOOLBOX のフォルダへ行く（同じ探し方）。
- 網が上がらなかった（BBA なし）ときも Y は効く（そのときの画面ループが Y だけを見る）。このとき `nm_net_shutdown` は KOS の `net_shutdown` を呼ばないが、危険は無い：BBA に触れた後の失敗は `net_init` の -1 だけで、そのとき KOS の `net_dev_init` 自身が `if_shutdown`（= `bba_hw_shutdown`：受信を止め G2 の割り込みを切って外す）を呼び、網のスレッドやソケットの層は作らない。残るのは `bba_if_start` の受信スレッド（セマフォで止まったまま）だけで、`arch_menu` の前に割り込みも止める（`src/plat_kos.c` の `mgr_plat_back_netdown` の注釈）。
- ホストの試験：`test/test_unit.c` の `t_back_decide`（断る理由と順番）・`t_back_pad`（押し始めから押しっぱなし、短い押し、他のボタンと一緒、ありえない状態、1 回に 1 回）、`test/test_http.py` の `BackTest`（ARM なしから・PC の ARM 中・質問中・書いた後・2 つ・印なし・`52 82` を断られる（網は落ちた後なので RESET の表示）・ARM できない・dcload・PC の接続が終わらない（`pcbusy`）・`make toolsdisc` の本物の CDI・「全部許可」中の VMU の書き込み（`sim?vmu_delay=` で書き込みを長くする）。失敗のあと idle に戻ることも見る。手順の順番 `quiesce lock arm find end bus netdown mount irqoff reboot` と、`52 82` がセッション中に送られないことを確かめる）。ホスト版の `POST /api/test/back` が UI のスレッドと同じ処理を呼ぶ（`clear=1` で `leaving` を戻す）、`POST /api/test/sim?fw_list=1,3,5,7` が b4 の位置の表。
- 実機：T6a（PC なしで戻る）は確認済み（LOG R256、2026-12-11、フォルダ 02 の DC TOOLBOX）。T6b〜d（PC が読んだ後、書いた後の拒否、dcload の下）と秒数は未確認。段階 0 の修正（下の純正 GDEMU・INFO・印の数・長い待ち）は実機未確認。

## ゲームの名前（`GET /api/sd/title`、`GET /api/sd/ls?titles=1`）

フォルダのイメージの IP.BIN（GDI は LBA 45000 のデータトラック、CDI は最後のセッションの最初のトラック（ファームが起動するトラック）の最初のセクタ）から題名・品番・版・日付・地域を読み、無ければ `name.txt` の 1 行目（`src/mgr_title.c`）。フォルダの中身の CRC で変化を見て RAM にキャッシュする（256 フォルダ、マウントのたびに捨てる）。壊れた `.gdi`・CDI は名前なしで、エラーにしない。仕様 §11.1。

## SD 書き込みセッション

1. 最初の `/api/sd/*` 要求（か `POST /api/session/arm`）で、G1 バス保護を外す →（NetGD と分かっていなければ）`52 00` だけを送り、5.20.0（NetGD）でなければ `E0` を 1 個も送らずに `503 no_sdw`（純正 GDEMU、単体でも dcload でも。段階 0）→ `E0 03` VERSION（`FW_CAP_SDW` が無ければ `503 no_sdw`）→ `E0 10 "NGSW"` に 600 秒で ARM → INFO で armed を確かめてから初めてデバイス 1 に触る → FAT32 を速いマウント（netgd-recv R217）。
2. 作業スレッドが 30 秒ごとに INFO（`E0 13`）を出してファームの無通信タイムアウトを延ばす。armed でない・拒否数が増えた → `lost`。以後 SD 要求は全部 `409 rearm_needed`。FatFs は**入出力なしで**忘れる（閉じたデバイス 1 に触ると KOS g1ata が止まるため）。
3. `POST /api/session/end`：未完了のアップロードの `~NGTMP.$$$` を消す → アンマウント → DISARM（`E0 11`）→ 画面に「Dreamcast をリセット」。b4 はリセットのあとでしかカードを読み直さない。

## ガード（DC 側で必ず守る）

`/`・`/NETGD.BIT`・`/NETGD.OGF`・`/01` とその中・マウント中のイメージのフォルダ・自分のフォルダ（単体起動のとき）は、変更（書き込み・作成・名前変更・削除）しない。それらを中に含むフォルダは削除・名前変更しない。`/GDEMU.INI`・`/GDEMU.CFG` は `force=1` + DC の A のときだけ。再帰削除で 64 を超えるときは DC の A。パスは ASCII だけ、`..` なし。

マウント中のフォルダ：b4 にはそれを答えるコマンドが無いので、`GDEMU.INI` の `reset_goto`（b4 が起動するフォルダ）、無ければ `GDEMU.CFG` の `image=`（netgd-recv の `ngfs_default_image`）。どちらも無ければ b4 は 01 を起動する（01 は元から守られている）。ファームの許可リストは別に、マウント中のイメージのクラスタへの書き込みを拒否する（INFO の `refused`）。

## ファイル

| ファイル | 内容 |
|----------|------|
| `src/main_kos.c` | KOS の起動、BBA を上げる、スレッド、画面ループ |
| `src/plat_kos.c` | KOS の時計・ソケット・`/pc/`・画面（BIOS フォント）・パッド・FatFs の時計 |
| `src/mgr_http.c` | HTTP サーバ（keep-alive、`Content-Length` の本体だけ、送受信は 16 KiB 以下、PUT の範囲は 16 KiB が既定）、ルータ |
| `src/mgr_json.c` | JSON の書き出しと読み取り |
| `src/mgr_core.c` | 鍵、イベント（`/api/events`）、ジョブ、許可（A／B）、作業スレッド、`/api/info` |
| `src/mgr_session.c` | ARM・keepalive・lost・再 ARM・終了 |
| `src/mgr_guard.c` | パスの規則とガード（netgd-recv の `ngfs_norm_path` の上） |
| `src/mgr_title.c` | ゲームの名前（IP.BIN・`name.txt`、キャッシュ。netgd-menu の `nm_text.c` をその場でコンパイル） |
| `src/mgr_sd.c` | ls／stat／statfs／probe／範囲の GET・PUT（`~NGTMP.$$$` → 名前変更）／mkdir／rename／delete／verify |
| `src/mgr_image.c` | イメージのジョブ（netgd-recv と同じ置き方：`NETGD.MF`・`NETGD.CKP`・連続確保・8 MiB ごとの確認点・`.NGP` → `.GDI`） |
| `src/mgr_ui.c` | 画面と A／B／START／X／Y（netgd-recv の `ng_btnguard` で「離したのを見てから」数える） |
| `src/mgr_back.c` | Y を 1 秒：DC Toolbox のメニューに戻る（判断・フォルダ探し・DISARM → `52 82 n` → 再起動。netgd-menu の `nm_fwpos.c`・`nm_slot.c` をその場でコンパイル） |
| `src/mgr_vmu.c` | VMU：取り込んだセーブマネージャ（`third_party/savemgr`）の答えを仕様の形に直す（エラーの形、許可、イベント、引数） |
| `src/vmu_kos.c` | KOS の VMU（セーブマネージャの `store.c`：変わったブロックだけをデータ → FAT → ディレクトリ → ルートの順に書き、読み直して確かめる） |
| `third_party/savemgr/` | vmu-workbench の `dc/savemgr` から写したもの（`VENDORED.txt`、fd43d79、MIT） |
| `host/` | ホスト版：イメージファイルの上の FatFs、`/api/test/*`（ボタン・ARM 喪失・画面・シミュレータの数） |
| `test/test_unit.c` | C の単体テスト（パス・ガード・JSON・要求の解析・ルートを直接呼ぶ） |
| `test/test_http.py` | ホスト版を起動して `http.client` で API を通しで試す（`tools/mksdcard --small` のカードから FAT32 イメージを作る） |

netgd-recv の `ngfs.c`・`ngblk.c`・`diskio.c`・`dev_kos.c`・`fwctl.c`・`fwxfer_kos.c`・`manifest.c`・`crc32.c` と FatFs は `../netgd-recv` から**その場でコンパイルする**（写さない。オブジェクトは `build/` に出す）。ホスト版は netgd-recv のテスト用の `test/dev_file.c`（カード）と `test/fwctl_sim.c`（NetGD b4 のファームのモデル）を使う。

## VMU

`/api/vmu/...` はセーブマネージャ（vmu-workbench `dc/savemgr` の `vmuapi.c`／`vmucore.c`／`store.c`、fd43d79）をそのまま使い、`src/mgr_vmu.c` が仕様の形に直す：

- エラー：`{"error": メッセージ, "code": c}` → `{"error": 仕様のコード, "message": ...}`（`no_space` → `507 vmu_full` など）。
- 書き込み：セーブマネージャが RAM で組み立てて止めた操作（202）を netgd-mgr の許可（`/api/approvals/{id}`、`approval` イベント）にする。DC の A で `store_commit_if`（版が同じときだけ書く）、B で拒否。START の「全部許可」中は待たずに書いて `200`。
- 引数：`type`・`protected`・`overwrite`（既定 0）・`keep_date` をセーブマネージャのヘッダ・引数に直す。
- VMU の抜き差しは**作業スレッド**が 0.5 秒ごとに見て `vmu` イベントにし、画面の 18 行目に `VMU: A1 B1! (!=bad)`（`!` は読めなかった VMU）を出す。画面のスレッドは VMU に触らない（VMU を読む数秒のあいだ store の鍵が取られ、画面とパッドが止まっていた）。
- **起動時の maple の探索に上限（2 秒）**：KOS は `main()` の前に最初の探索の完了を無期限に待つ（`maple_wait_scan`）。KOS 2.3 は、コントローラが「ある」と言う拡張ソケットの機器がデバイス情報に答えないと、そのポートを完了にしない（`maple_irq.c`）。2026-12-05 の実機：答えない VMU を A2 に挿して起動すると黒い画面のまま（`main()` に来ない）。`main_kos.c` が待ちを自前の 2 秒までのものに差し替える。答えない機器は KOS が認識しないので `present: false` のまま（挿さっていることを知る手段が KOS に無い）。
- 読めない VMU：`store.c` は 1 ブロック 3 回（KOS の待ちは 1 回 100 ms）で諦め、`present: true, readable: false`、中身の要求は `503 vmu_unreadable`。256 ブロック無いカードは答えなくなったブロックで止まる。雑音だけのカードは読めて「未フォーマット」。`test/test_store.c` が偽の maple（`test/fake_kos/kos.h`）で `store.c` を動かして、呼び出し回数に上限があることを確かめる。セーブマネージャ自身の `/api/events?id=` は出さない（`/api/events` は仕様のもの）。
- 日時（`date`）：BCD でない書き方（KOS の vmufs は 1998 年を `19 fe`、2000 年以降の世紀を `0x1a` で書く。R219 の実機で `BLEEMMC`・`KOSVN00` などが「19fe」と出た）はセーブマネージャの `vc_decode_timestamp`（fd43d79）が直して読み、読めなければ `null`。
- 仕様と違うところ：`copy` の結果の `copied` は名前の並びでなく数（セーブマネージャが名前を残さない）。

## ビルド

```powershell
cd tools\netgd-mgr
.\build.ps1                 # netgd-mgr.elf（DreamSDK、H:\DC\tools\dc-bba-tools の Invoke-DreamSdkBash）
.\build.ps1 -Cdi            # + netgd-mgr.cdi（単体起動用）
.\build.ps1 -NetIp 192.168.10.2
```

ホスト版とテスト（gcc と Python 3）：

```sh
make -f Makefile.host           # build/netgd-mgr-host(.exe), build/test_unit(.exe)
make -f Makefile.host test      # 単体テスト + HTTP テスト
```

ホスト版を手で動かす：

```sh
build/netgd-mgr-host mkimage sd.img 128 1024
build/netgd-mgr-host import sd.img <フォルダ>
build/netgd-mgr-host serve sd.img --port 8080 --mode dcload --pc-root <"/pc/" にするフォルダ>   # --no-pc-sources で KOS 版と同じ pc_sources: false
```

## 実機でしか確かめられないこと

- KOS の TCP で 1 MiB の範囲を 16 KiB ずつ受けて安定するか（不安定なら `MGR_MAX_RANGE` を下げる。PC は `/api/info` の `limits` を見る）。
- dcload の下で `nm_net` の立ち上げ（画面の `net:` 行が `PC ... answered ARP` まで進み、`http://<IP>/` が開くか）。`exit: true` で dc-tool-ip に戻るか（DC00）。
- 600 秒の ARM と 30 秒の INFO で無通信タイムアウトが本当に延びるか（`left_s`）。
- KOS のスレッド 5 本（受付・HTTP 3・作業）と g1ata の鍵の組み合わせ。デバイス 1 が答えないときは dev_kos.c の 60 秒の見張りが `arch_abort` する。
- 画面の表示とパッド（A／B／START／X／Y）。
- Y を 1 秒の「戻る」：DISARM → `52 82 n` → `arch_menu` で DC TOOLBOX のメニューが出るか（rstgrace のファームで）。手順は `docs/research/hw-tools-disc.md`。
- VMU の読み書き（maple）と、HTTP のスレッドから VMU を読むときの待ち（`/api/info` が初回は VMU を全部読む）。
- `make cdi` の CDI は `mkdcdisc -N`（詰め物なし、約 6 MB）。NetGD b7v14 の GDmenu から起動できるかは未確認（`make cdi CDI_FLAGS=` で以前の約 740 MB の詰め物つき）。
- 終わりの画面（赤い全画面・大きな文字・かなの行）の見え方。かなの字形は KOS の `bfont_find_char_jp` で起動時に写す（JIS 0x2472 など）。
- 単体起動での `NETGD-MGR.TAG` の保護（`guard.self_folders` に出るか、そのフォルダの削除が `403 self` か）。`netgd install-mgr` の A の画面（`Protect /NN as netgd-mgr's own folder` が 2 行で読めるか）。
- 何も書かずに `end` したときの普通の画面（赤くならない）と、書いた後の赤い画面の下の行が切れずに読めるか（どの行も 50 文字以下）。
- VMU の書き込みの A／B／時間切れ：`tools/netgd/hwtest/vmu-write-test.ps1`（手順は `tools/netgd/README_ja.md`）。
- 実際のゲームの IP.BIN の名前（`ls?titles=1`）と、大きな CDI（数百 MB）で記述子まで FatFs がクラスタの鎖をたどる時間。

## 誰の要求を受けるか（仕様 §3.1）

認証は無い（直結前提）。その代わり DC は次を必ず確かめ、外れた要求は `403 forbidden` にする。

- `Host` は IP アドレスそのもの（DNS リバインディング対策）。ブラウザのページからの要求（`Origin`）は PC 上のもの（`localhost`・`127.0.0.1`）と DC 自身だけ（CSRF 対策）。CORS のヘッダもそのときだけ返す（`*` は返さない）。
- 最初に要求した PC のアドレスだけを、netgd-mgr が終わるまで受ける。画面の `PC:` と `/api/info` の `client` に出る。外すのは DC のパッドだけ：X を 2 秒押し続ける（次に要求した PC が持ち主になる。API からは外せない）。
- 黙った接続は 10 秒（ヘッダ）／15 秒（本体の 1 回の受信）で閉じる。
- アップロード中・途中で切れたときの `~NGTMP.$$$` は `GET /api/sd/ls` に出さない（`all=1` で出る）。
- 8.3 の別名（`SONICA~1` のような名前）を通した変更は断る（`reason: "alias"`）。

テスト：`make -f Makefile.host test`（単体テスト、パーサのファザ `test/test_fuzz.c`、HTTP テスト）。
