# NetGD 計画（2026-11-20 立て直し、R188 まで反映）

NetGD は [OpenGDEMU](https://github.com/cepawiel/OpenGDEMU) のフォーク。ドリームキャストの GD-ROM ドライブを
置き換える基板（GDEMU 系）のファームウェアと FPGA コアを、オープンソースで作る。

## 目標

| # | 目標 | 判定基準 |
|---|------|----------|
| **G1** | **GDEMU 6.0 基板で正常動作**（上流 OpenGDEMU は v5.5 / v5.15b クローンのみ対象） | 6.0 基板に書き込み、GDI/CDI のゲームが起動・プレイできる |
| **G2** | **ブロードバンドアダプタ（BBA）経由で SD カードにゲームイメージを書き込める**（本家 GDEMU では不可） | PC から BBA 経由で送ったイメージが SD に保存され、そのまま起動できる |
| **G3** | **本家 GDEMU と同等の機能を持ち、より高性能** | 機能差分表の全項目が「同等以上」。読み込み時間などの計測値が本家以上 |

## いまの状態（実測）

**未解決の問題は [`docs/research/open-issues.md`](research/open-issues.md) に 1 つにまとめた**（重さ順、何が何を止めているか、誰ができるか）。

**2026-11-23 追記（R180〜R188、main `cf63c921` 時点）**：
- **ロック前提（R177・R180、2026-11-22 の判断）**：6.0 の MCU はロック済みとして扱う。SWD は応答が無いまま。ERASE はユーザーだけが決める（普段の手順として勧めない）。**NetGD は今も実機で一度も動いていない**。ERASE 後の立ち上げ計画（`docs/research/gdemu60-bringup.md`）、何も駆動しない `census` ファーム（`common/pincensus`）、SWD を使わない導入の道が無いことの調査（`docs/install-routes`）は main に取り込み済み。
- **純正の規則（R181〜R183）**：プリギャップから始まる読み込みは次のトラックとして扱う。プリギャップの 0 のセクタは、そのトラックが送る大きさ（音声 2,352・Mode 1 2,048・CDI の Mode 2 は 2,324 B）。純正の DMA（seq 25・25b）：データトラックは動く。音声 1 セクタを長さちょうど（2,352 B）で DMA すると終わる（G1 DMA は 32 B 単位で書くので要求より 16 B 先まで書く）。32 B に切り下げた長さ（2,336 B）では純正が BSY のまま固まった（R176 の XEND に続く 2 つ目）。**NetGD の DMA が 32 の倍数でない長さを送り切れるかは未確認**（open-issues OI-04）。
- **FPGA（R184）**：配置配線後のネットリストと RTL が、仮ピン・RETIMING なしで 3,918 行一致（`feat/agm-gatesim`、main に取り込み済み）。形式的な等価性ではない。
- **G2 の転送（R185・R186）**：KOS の TCP の直し（`tools/kos-patches/net_tcp-rx-fix.patch`）と、独自の UDP の g2x（`tools/g2bench`）。Dreamcast 側の受け手 `tools/netgd-t2`（NGTP、`ngtp_srv`）。メニューの BBA の立ち上げは DHCP なし（R187）。2E は `WaitHost` で −1,888 B（R188）。2E `release-z` の `resident,sd-fast` は used 116,336 B・空き 6,544 B。
- **2026-11-23 の実機の結果（純正 GDEMU 6.0 + Dreamcast + BBA。LOG にはまだ無い）**：
  - `g2netbench`（g2x）：すべての計測が通った。最高 2,602 KB/s（`tools/g2bench/host/g2net_002.txt`）。
  - `g2netbench_tcpfix`：p1・p2 は通り、p3（64 KiB のフレーム）の途中でアプリが終わった。**原因は調査中**（`diag/hw-exit`、main の外）。
  - `netgd-t2`（`T2_NO_DRIVE=1`）：起動の約 10〜20 秒後に終わり、ポート 20039 は一度も開かなかった。**原因は調査中**。
- **まだ実機で走らせていないもの**：netgd-menu の初回起動（純正の上。純正では NOFW の画面までしか進まない）、gdprobe seq 25c（純正が固まる可能性がある）。手順は `docs/research/hw-runbook.md`。
- **既知の限界**：メニューの listen のソケットを残して使い回す方式の小さい危険（R187）、`WaitHost` の速さが実機で未計測で `ide.rs` を通るホストテストが無い（R188）、KOS の `poll()` とソケットのミューテックスのロック順の逆転（ソースを読んだだけ、open-issues OI-11）。

**2026-11-22 追記（R170〜R179、merge/batch10 `8ea9c828` 時点）**：
- **純正の読み込み・ヘッド・CTRL の規則（記録 21〜24、R172〜R176・R179）**：
  - 件数 1 以上の CD_READ は成功・拒否にかかわらずヘッドを開始 FAD へ動かし、成功ならさらに送った数だけ進む。
  - 読める範囲は各トラックの [開始 FAD − 150, データの終わり)。プリギャップは 0 埋めで読め、範囲外の開始は 5/21/00。
  - REQ_STAT・GET_SCD のトラック番号は、どこでも前の問い合わせのまま。トラックの外では REQ_STAT・GET_SCD の CTRL/ADR は常に 0x41（CTRL 4・ADR 1、R176。R179 で音声だけの CDI 11 のリードアウトでも確認）。
  - データの終わりを越えて隙間へ入る読み込みで、純正は実在部分を送ったあと BSY のまま止まる（NetGD は転送の前に 5/00/00 で断る）。
- **NetGD の対応**：`fix/head-rule-seq21`（`2bdb6703`、merge/batch10 に含む）で seq 21〜24 の HD_・GP_ 行が純正と一致。残る差は CDI 04 の Form 2 の 2,324 B（form2-sectors はオフ）と、純正が止まる XEND（R176・R179）の 2 つだけ。実機は未確認。
- **g2netbench（G2 の H6、R175・R178）**：KOS 2.3 の TCP（NGTP）受信は、16 KiB・窓 20 KiB で約 2 MB/s が上限（チェックサムなし 2,133 KB/s、ありは 1,566 KB/s）。フレームが窓より大きい 32 KiB 以上は 4〜6 KB/s まで落ち、64 KiB の D6 は CRC が合わず（R175）使えない。速くするには KOS の TCP を直すか、独自の UDP 転送（R7）。UDP は 1,200 個/秒で取りこぼしなし、2,500 個/秒で約 17 %（R178）。
- **SWD（R177）**：Pico + debugprobe は ATSAM3U2E の SWD から応答を得られない（DP が無応答、原因は未解決）。候補は JTAGSEL・TST の状態だが未確認。ユーザーの判断で調査は一時停止。ERASE には触れていない。このため純正のバックアップも NetGD の書き込みもできず、**NetGD は今も実機で一度も動いていない**。

**2026-11-22 時点（R146〜R169、main `76047d42`）**：
- **main に取り込み済み**（`merge/batch7`・`merge/batch8`、R168）：
  - 純正の規則：同じフォルダへの再切替（何もしない）、DEVICE RESET（再検出・UA・ヘッドを戻す）、REQ_STAT のヘッド位置、ERROR の前の sense key の保持（sticky ERROR）、音声だけの CDI のディスク形式 1（R155・R159〜R163）。
  - FPGA：スロット 32（SECNR の下位バイトだけ書く）、ERROR の err_lo（ビット 0〜1）を PACKET の書き込みとリセットまで保持（R163）。
  - SD・FAT：embedded-sdmmc 0.9.0 を同梱し、4 件の crash を直す（LFN・BPB の 0 除算・範囲外クラスタ・循環するディレクトリ、R165・R168）。`fat.rs` の細工カード対策（R168）、ホストだけの自前の FAT 読み込み（R165）。
  - 名前の trim と GAME.CFG（256 B を超えるものは最後の改行まで、R168）。
  - CI：fwsize ゲート（`tools/fwsize/check.py --gate-2e`）。2E `release-z` は 117,232 B で、上限 122,880 B まで 5,648 B（R168。R188 の時点では used 116,336 B・空き 6,544 B）。`tools/ci-local`（この PC で build.yaml と同じ確認、約 17 分、R168）。
  - gdprobe：seq 17（`swap_reswitch`・`devreset_only`、R160）、seq 18（`detect_time = 400`、R161）。
  - ピン探し：Supra での `pinfind` ビルドが通り、ゲートレベル・シミュレーションも通った（R162・R169）。
  - g2bench の計測（R166・R167）：dcload の /pc/ の読み込みは 1 回あたり約 26 ms の固定費。`-f` ありで 16 KiB 約 5 MB/s。計測ツール（`feat/g2bench`）は R170〜R179 の取り込みで main に入った（2026-11-23 に確認）。
- **Supra の RETIMING（R169）**：R99・R106・R158 の Supra の大きさ・資源は RETIMING ありの値で、そのままでは本体コアの CDDA が無音だった。`fix/agm-no-retiming` で RETIMING を止めた。新しい値は LUT 2,241、LZMA 42.1 KB、48 MHz 系の Fmax 97.9 / 92.7 MHz（R169）。配置配線後と実機は未確認。
- **NetGD の対応状況**：
  - DEVICE RESET と同じフォルダへの再切替は、main で純正に合わせた（R159〜R161）。切替の窓は GDEMU.ini の値に従い、キーが無ければ 500 + 250 ms（R135）。
  - DEVICE RESET の再検出中のコマンドには、純正も NetGD も NOT READY 2/04/01 を返す（R164）。
  - 実機で未確認：起動時のリセット（BIOS・KOS）のあと、detect_time の間 NOT READY と UA が出ても起動できるか。
- **gdprobe の seq 19・20**：`devreset_cmd`（再検出中のコマンド、R164）は `feat/gdprobe-seq20`（`addeb4f6`）にあり、merge/batch10 で main に取り込み済み（2026-11-23 に確認。以前の「main の外」は古い）。

**2026-11-21〜22 の実機の結果（R115〜R124）**：
- **基板**：6.0 の SWD は 7 ピンヘッダの 4 = SWDIO、5 = SWCLK、7 = GND（導通で確定、R116）。CHIPID とロックの有無は SWD のアダプタ待ち（手順は `tools/fwbackup/README_ja.md`）。
- **純正の正解データ（P5.5）**：純正ファームの GDEMU 6.0 に gdprobe を 8 回実行し、dcload-ip の CDI、GD-ROM の GDI（03・08）、CDI（04・05）、拒否される GDI（06・09）、空フォルダ（07）の応答を記録した
  （`docs/research/probe-records/`）。読み出したデータは 5,000 セクタ以上すべて期待値と一致。
- **NetGD への反映**：R118 で 8 件を純正に合わせた。R123 の再比較で残った差のうち、lead-out・ASC/ASCQ・REQ_STAT の繰り返し回数・IDENTIFY（R125）と、
  切替のあとの NOT READY の窓・CHECK のレジスタ・中身の無いフォルダへの切替（R126）も純正に合わせた（ホストテストと予測で確認、実機は未確認）。
  さらに切替後の状態とヘッド位置（R130）、存在しない番号は 01 をマウント（R132）も純正に合わせた。切替の時間は GDEMU.ini の値に従う（純正も同じ、R129）。キーの無いときは純正と同じ 500 + 250 ms（R135。R126 の 150 + 150 ms を訂正）。
  残る差は D10（`0x10` の生セクタ 2,352 B。main に取り込み済み、R148）、D11（純正が拒む GDI の形、受け付けたまま）、D14（CDI の postgap のセクタ長。`feat/form2-sectors` は main に取り込み済み・既定オフ、R151）、D15（バージョン）。
  CD_READ の種別検査（D8・D9）は純正に合わせて取り込んだ（R134、main のコミット `aba48c5c`、実機未確認）。
- **スタック**：2E の最も深い経路（マウント）は R131 で約 2 KB 減らし、余裕は約 230 B → 約 2.2 KB（静的な見積もり、R127・R131）。
- **スタックの実測**：機能 `stack-hw`（既定はオフ）を付けると、リセット以降の最高水位を 0xE0 のサブコマンド 9 で読める。netgd-menu の情報画面（X）と netgd-recv の `NGD:STACK` 行に出る（R133）。`feat/stack-highwater` は main に取り込み済み。
- **NetGD を実機で動かした確認はまだ無い**（G1・G2 の実機検証はこれから）。

以下の表は 2026-11-20 時点（LOG R1〜R88）の PC 上のビルドとテストの結果。

**R88 時点の要約**：CI（`build.yaml`・`kos.yaml`）はコミット 35285878 で全ジョブ成功（R87）。ファームの text（`DEFMT_LOG=off`）は
4E 120,284 / 2E 120,296 / v60 66,724 / 2E `resident,sd-fast` 122,112（アプリ領域 122,880 B、512 B 丸めと CRC を入れて残り数百 B）。
`netgd` と `embassy-atsam3` の rustc 警告は 0（R74。残る約 3,100 行は自動生成の PAC の「lifetime elided」）。
下の表の件数は記録した時点のもの（その後のテストの追加は各 R を参照）。

| 項目 | 状態 | LOG |
|------|------|-----|
| MCU 4E（`mcu/netgd`、`cargo build --release`） | 成功。警告は従来どおり（R53 では 13 件）。`resident`（0x82000 リンク）版も成功 | R21, R53, R60 |
| MCU 2E（`sam3u2e`） | 成功。text 118,312 B、フラッシュの空き 約 13 KB。`resident` 版は 119,296 B で残り 3,584 B | R53, R60 |
| MCU 6.0 向け `board-v60`（`sam3u2e` + FPGA ローダー） | ビルド成功。`.rbf` を置かないと起動時に `NoBitstream`（LED 5 回点滅）。`resident` 版も成功 | R57, R60 |
| 自己更新プログラム `mcu/fwupdater` | ビルド成功（888 → 2,188 B、ファームに埋め込み）。純粋ロジックのホストテスト 5 件パス | R46 |
| 常駐ブート領域 `mcu/bootcore`（対策 B の S0） | ホストテスト 133 件以上パス（本物のフォーマッタの FAT 34 個、電源断、取り決め）。`sizeprobe` 5,902 B（8 KB に収まる） | R58, R61, R67, R70, R83, R86 |
| `common/fatmap`（VFAT の長い名前・エクステント） | ホストテスト 47 件以上パス | R82, R86 |
| `common/sdfast`（先読み予測・CMD6・検証） | ホストテストパス | R72, R75 |
| FPGA ローダー `common/psload` | ホストテスト 17 件パス（偽 FPGA、旧ループとの波形比較） | R57 |
| ホストテスト `common/lzma` | 5 件パス | R1, R46 |
| ホストテスト `common/gamecfg`（GDEMU.INI を含む） | 28 件パス | R53 |
| ホストテスト `common/discimg`（GDI/CDI・ATAPI・ATA・書き込みセッション） | 89 件パス | R53 |
| ホストテスト `tools/gdprobe` | C 47,211 チェック、compare.py 17 件パス。KOS 部分は CI でだけビルド | R31, R35 |
| ホストテスト `tools/mksdcard` | 17 件パス | R28 |
| ホストテスト `tools/netgd-send` | 42 件パス | R30 |
| ホストテスト `tools/fwbackup` | 59 件パス（probe-rs はラッパー経由のみ、0.32.0 だけ許可） | R43 |
| ホストテスト `tools/fwimage` | 17 件パス（実際の 4E・2E の ELF を使用）。形式 2 と形式 3 | R46, R60 |
| ホストテスト `tools/netgd-fwupd` | 872 項目パス（偽の更新プログラムでの成功・各エラー・再開）。KOS 部分は CI でだけビルド | R52 |
| ホストテスト `tools/netgd-expect` | 10 件パス。予測記録どうしの比較で差 0 | R55 |
| ホストテスト `tools/netgd-recv` | 中核の 29 シナリオ（quick 351 / full 567 切断点）が Windows・Linux（WSL）で通過。full は Windows 55.5 秒、Linux 11.3 秒。KOS 部分は未ビルド | R62 |
| FPGA シミュ（v5.5、Cyclone II の既定） | `test.py` 30・`test_cdda.py` 3・`test_timing.py` 5・`test_top.py` 5 件パス。Verilog はコミット済みと一致 | R1, R3, R25, R39 |
| FPGA シミュ（AG16K、`NETGD_FPGA_TARGET=ag16k`） | 同じ 4 本がパス。`test_fifo.py` 10 件で旧 FIFO と 1 サイクル単位で一致 | R39 |
| AG16K 向けブロック RAM FIFO | LUT 2,821（17 %）、M9K 14 個。オープンな Yosys の推論は確認済み、AGM の `synth_agm` では未確認 | R39 |
| CI `build.yaml` | 5 ジョブ（firmware・host-tests・gdprobe-host・tools-host・fpga-sim）。firmware は 4E・`resident`（4E・v60）・2E `resident,sd-fast` をビルド。35285878 で全成功 | R35, R50, R62, R87 |
| CI `kos.yaml`（KallistiOS 2.3.0） | `netgd-recv`・`netgd-fwupd`・`gdprobe` の ELF をビルド。35285878 で成功（実行 44717854323） | R35, R62, R87 |

**実装済み**（コード上。すべて実機未検証）：
- **G2（BBA 経由の SD 書き込み）**：F1〜F5・F13（R16）、F6〜F8（書き込みセッション・MBR 保護・FNV-1a。R38）、PC 側 `netgd-send`（R30）、Dreamcast 側 `netgd-recv`（R48。R62 で指摘 11 項目の修正を反映）。マウント時間は FAT のまとめ読み＋2回読みの CRC 照合（R68）と、`f_expand` 用の空き領域の表（R80）で対策済み（実機の `ms=` は未測定）。
- **G3（本家同等）**：番号フォルダ（`01` = GDmenu）と既定マウント、`0x52`（番号指定・次／前・バージョン応答。R14）、ボタンの番号順送り（R14、R21）、`GDEMU.INI`（`reset_goto`・`open_time`・`detect_time`。R27、R53 で R45 の指摘を修正。open/detect の NOT READY の窓は既定で無効）。CDI のデータ位置の修正（`start_lba + pregap - 150`。R36）。
  GDI の引用符付き・BOM 付きの名前（R65）と最大 128 バイトの名前（R86）、ファームの VFAT の長い名前の照合（R82）。
  **D-1（トラック2本の CDI でセッション2が返らない）は修正済み**：CDI のセッション情報で REQ_SES と起動領域を決める（R71）、セッション3つ以上とプリギャップ（R78）、ファームのトラックのセッション番号（R86）。
- **G3-4 の高速化**（すべて既定ではオフ、feature `sd-fast`）：`fast-complete`・`sd-multiblock`・`sd-highspeed`（R72、R73 のレビュー、R75 で修正）。HSMCI の CRC・タイムアウトの取りこぼしは既定のビルドでも修正済み（R75）。
- **自己更新（`0xF9`）**：対策 A（CHIPID 照合、ベクタ検査、検証後のみリセット、FWS=6 など。R46）。対策 B の S0〜S2 と、常駐部とアプリの取り決め（世代 1）の両側をホスト側まで実装（R58〜R61、R79、R83〜R86。下の「自己更新」節）。転送中の電源断などで起動不能になる窓は、対策 B の SD 復旧が実機で動くまで残る。
- **基板ごとの FPGA ローダー**：`common/psload`、feature `board-v55`（既定）／`board-v60`（R57）。6.0 のローダーのピン 5 本は v5.5 の値を仮に使っており未確認。
- **ATAPI 応答の疑い D-2〜D-5**：純正 GDEMU 6.0 の最初の記録（CDI、R117）で決まった分を修正（D-2、D-3 の CDI、D-5 の一部。下の節）。GD-ROM（GDI）に関わる分は GD-ROM の記録を取るまで変えない。

**ツール**（一行ずつ）：
- `tools/gdprobe`：純正 GDEMU と NetGD に読み取り系コマンドだけを送る KOS 製プローブ。PC 側の `compare.py` で比較（R19、R22、R31）。純正での記録は R117〜R124 で 8 回取得し、R155・R159 で記録 15・16（レジスタのポーリング・DEVICE RESET・同じフォルダへの再切替）を追加。
- `tools/mksdcard`：調査用 SD（`03`〜`06`）を決定的に生成（R28）。
- `tools/netgd-expect`：NetGD が純正と同じ形式で返すはずの記録を出す。純正の記録と `compare.py --only-common` で比べる（R55）。
- `tools/fwbackup`：SWD で 6.0 の純正フラッシュを読む（`check` / `dump` / `inspect`。probe-rs 0.32.0 のみ）（R33、R40、R43）。実機の 6.0 では `check` が `NO_TARGET`（R177）。ロック前提のため `dump` は使えない見込み。
- `tools/fwimage`：自己更新用の OGFW イメージを作る。形式 2（今の基板）と形式 3（常駐部、feature `resident`）（R46、R60）。
- `tools/netgd-send`：PC 側の送信（`prepare` / `collect` / `status`）（R30）。
- `tools/netgd-recv`：Dreamcast 側の受信（KOS + FatFs、チェックポイント、FNV-1a 照合）（R48、R62）。
- `tools/netgd-fwupd`：BBA 経由でファームを更新する KOS アプリ（形式 2、`0xF9`）。コミット済み（`a85ff42a`）。実機未検証（R52）。

**ハードウェア**：
- 純正ファームの 6.0 での調査（P5.5）と導通確認は済み（R115〜R124）。NetGD を書き込んだ実機の検証はまだ（G1〜G3 とも P6 待ち）。
- GDEMU 6.0 は MCU が ATSAM3U2E、FPGA が AGM AG16KDDF256（型番末尾に「M」なし、外付けフラッシュなし）。MCU から FPGA をパッシブシリアルで起動する方式がほぼ確実（R6、R41、R49）。PS のタイミングは公開されていない（R49）。
- SWD には Raspberry Pi Pico（Debug Probe）を使う。ESP32 は不可（R42）。6.0 のヘッダは穴だけでピンが無いので、はんだ付けが要る（R44）。SAM3U2E の CHIPID の期待値は `0x281A0761`（R24）。
- オーナーの作業：純正 GDEMU での gdprobe 試験（**済**、R117〜R124・R155・R159）、SWD の導通確認（**済**、R115・R116。UART・ERASE パッド・PA23/24/25・PB1/2 は未）、SWD で CHIPID を読み、ロックが無ければ `fwbackup dump`（**不可**：R177 で SWD が無応答。2026-11-22 の判断で 6.0 はロック済みとみなす）。

**次の山場は実機**：SWD で CHIPID を読みバックアップ → NetGD を書き込み → G2 のファームと `netgd-recv` の実機試験、gdprobe で純正の記録と比較（差分テスト）。G1 は分岐 A の確認（PA23/24/25・PB1/2 の導通）と PS のタイミング。

**R63・R77 の割り当ての結果**（すべて完了、LOG に記録済み）：AG16K のツールの道筋（R69：この PC では合成できない、Supra が要る）、
ビットストリームの置き場所（R66：SD の `NETGD.BIT` を既定、Supra の実サイズが約 53 KB 以下なら埋め込みも可。**R99 で実サイズは LZMA 後 37.7 KB と判明**。最終判断は PS の転送時間と実ピンでの再測定の後）、
G3-4（R72・R75）、FAT の実イメージ試験（R67・R70）、GDI の名前（R65・R86）、マウント時間（R68・R80）、P3（R74）、P5 改名（R76）。

**ソフト側の残り（実機なしでできるもの）**：
- R88 で進行中：古いコメントの修正、`read_ip_header` の起動トラックの推定を起動領域の判定にそろえる、`trim` の共用（2E −0.5 KB）。
- 2E のフラッシュの削減案 2（`opt-level="z"`、約 −7.5 KB）は、オプトインのプロファイル `release-z`・`release-z-hot-s` として用意済み（R98）。既定にするかは実機で速度を比べてから（`docs/research/flash-budget-2e.md` §7）。
- NetGD 専用メニュー `tools/netgd-menu`：設計（R97）、手順 1〜8（R101）、手順 9 の UDP 探索と手順 11 の箱絵（R108）、レビュー（R104）の指摘の修正（R109）。手順 10（ファーム更新）と 12（実機の数字で決めるもの）が残る（どちらも「実機の後」、open-issues OI-20）。KOS の層は CI でコンパイルを確かめるだけで、実機は未確認（初回の実行は `docs/research/hw-runbook.md` §5、まだ走らせていない）。R187 でメニューの BBA の立ち上げを DHCP なしにした。
- v5.5 用の `OpenGDEMU.rbf` は、CI（`.github/workflows/fpga.yaml`、上流の公開の Quartus のイメージ）で作れる（R103）。リポジトリの rbf は R105 のもの（番号つき ack と Status）。2E の `resident,sd-fast` は `release-z` でしか入らないので、CI もそれで確かめる（R111）。
- AG16K：Supra での手順は `fpga/agm/`（R106。WSL 上での再現は R158）。6.0 の実際のピン配置が分かれば、基板用のビットストリームを作ってファームに埋め込める（埋め込んでも約 10 KB 余る）。PS で流す時間は約 1.2〜1.7 秒と見積もった（実機で測る）。
- `embedded_sdmmc` を自前の FAT に置き換える（−4〜−7 KB の見積もり、作業は大きい）。ビットストリームを埋め込むことになった場合に検討。
- それ以外の大きな課題はすべて実機・純正の記録が要る（下の P5.5・P6）。

## フェーズ

### 基盤（G1〜G3 共通）
- **P0 ビルド復旧** — 完了。
- **P1 ドキュメント** — README / AddressMapMCU / `ide.rs` 冒頭を実装に合わせた。FPGA の古い docstring も修正（R25）。完了（レビュー済み）。
- **P2 CI** — 完了（GitHub 上で稼働。R35・R50。R50 の失敗 2 件は修正済み、R62。修正後の結果は LOG に無い）。
- **P3 警告掃除** — 完了（R74）。5種類のビルドで警告 0、フラッシュの内容はバイト単位で同一。自動生成の PAC の警告は範囲外。
- **P4 ホストテスト拡充** — 完了（R9）。ディスクイメージ解析と ATAPI 応答ビルダを `common/discimg` に切り出し済み（現在 89 件。上の表）。
  - 境界：`gdi::parse`（`gdi.rs`）のテキスト解析、`cdi::parse`（`cdi.rs`）の記述子解析、
    `ide.rs` の応答ビルダ（`bcd`・`put_msf`・REQ_SES・GET_SCD・TOC）。グローバルを読まず引数で受ける形に。
  - 手順：先に現行コードの出力を固定する特性テストを書き、切り出し前後で同じ入力→同じ出力を担保する。
- **P5 改名** — 完了（2026-11-20、R76）。クレート・バイナリ・フォルダを `netgd`（`mcu/netgd`、ELF は `target/thumbv7m-none-eabi/release/netgd`）に。IDENTIFY の機種名・FPGA のファイル名など上流の名前は残す。

### G1：GDEMU 6.0 対応
> **実物の写真で判明（2026-11-20、`docs/boards/gdemu60/README.md`）：MCU は ATSAM3U2E、FPGA は AGM AG16KDDF256。**
> MCU は既存の `sam3u2e` feature で対応できる見込み。FPGA は Cyclone II ではないため、ツールチェーン・IP・
> ビットストリームの作り直しが G1 の本体になる。フラッシュが 128 KB しかないので、ビットストリームは SD から読む方式が有力。
- 調査結果（`docs/research/gdemu6-and-parity.md`）の要点：公式の GDEMU に「6.0」は無く、6.0 はクローン独自の名称と見られる。
  AG16K の型番規則上「DD」は DDR 内蔵を意味し、ARM コア内蔵の SoC 品の可能性がある（要確認）。
  パッシブシリアルでのコンフィグに対応しているとされるが、ピン・タイミング・ビットストリームのサイズは非公開。
  開発ツール Supra は Quartus 13.1 と併用、または Yosys 内蔵という報告がある。オープンなツールは見当たらない。
- web 調査の追加（`docs/research/web-findings-2026-11.md`）：AG16KDDF256 は FPGA + Cortex コア + DDR 128 Mbit + **SPI フラッシュ**を
  1 パッケージにした品（AGM データシート）。ただし型番末尾に「M」の無い品は内蔵フラッシュを持たないとされ（R49）、基板にも外付けフラッシュが無いため、MCU からの起動になる。
  オープンなツールとして `pablomarx/rodinia`（Supra を解読。付属 Yosys の `synth_agm` → `.vqm` → `af` で P&R、PLL は `alta_pllx`）がある。
- **移植設計**：`docs/design/g1-ag16k-port.md`（Fable、LOG R32）。判断の分岐 ― A：MCU が PA23/24/25・PB1/2 で FPGA をパッシブシリアル起動（最有力）／
  A'：同じ方式で別のピン／B1：FPGA が内蔵フラッシュから自分で起動し、JTAG が出ている／B2：JTAG も無い（行き止まり）。作業2（導通確認）で決まる。
  U2 の型番末尾に「M」が無いことを写真で確認（LOG R41）、AGM のマニュアルで「M」無しは内蔵フラッシュ無しと裏づけ（R49）→ **分岐 A がほぼ確実**。
  コンフィグ用ボールの対応（R49）で、設計 §2-4 の推定は DDF256 には当てはまらないと訂正済み。
  コンフィグ方式の詳細とローダーの設計は `docs/research/ag16k-config.md`（PS のタイミングは未公開、純正の起動波形で確かめたい）。
  資源は AG16K の 17〜23 %（容量は問題なし）。FIFO のブロック RAM 対応で 2,821 LUT・14 M9K（LOG R39）。
  問題は、2E のフラッシュ（埋め込みの上限 約 46〜67 KB に対し見積もり 55〜75 KB。R54 の配置見積もりでも境界線上）と、AGM の `synth_agm` でのメモリ推論。
- **G1-1 調査** — 済（上記）。6.0 基板の MCU / FPGA / 水晶 / ヘッダ配置を公開情報から洗い出し、v5.5 との差分を表にする。
- **G1-2 実物確認（ユーザー）** — 部品の写真による確認は済（R6、R41）。SWD は済（7 ピンヘッダの 4 = SWDIO・5 = SWCLK・7 = GND、R115・R116）。UART・ERASE パッドの位置、PA23/24/25・PB1/2 が FPGA の方へ伸びているかは未（細いプローブが要る）。
- **G1-3 移植** — 進行中。ボード差分を Cargo feature（`board-v55` / `board-v60`）で切り替え、FPGA ローダーは `common/psload` に切り出し済み（R57、ホストのみ）。FIFO のブロック RAM 対応は実装済み（R39）。
  AG16K のビットストリームは Supra が要る（R69。Quartus で EP4CE15F23 として合成 → Supra の Migrate、または `synth_agm` → `af`）。**R99：Supra 2026.03（Linux 版、ネットワークなし）でビルドできた**。M9K 14 個、ロジック 13 %、LZMA 後 37,727 B。手順は `docs/research/ag16k-supra-build.md`（inout の後処理 `fixio.py` が必須、PLL は `alta_pllve`）。6.0 の実際のピン配置が分かれば、基板用のビットストリームを作れる。6.0 の PS 用ピン 5 本は v5.5 の値を仮に使用（未確認）。ピン探し（設計 2-4 の方法 2）：Supra でのビルドとゲートレベルのシミュレーションは通った（R162・R169・R171。段階 0・1 は RETIMING 修正のあとで作り直し済み）。**実機では一度も走っていない**（ロック前提のため止まっている。open-issues OI-08）。公開資料にはボール表・BSDL・PS のタイミングが無いが、Supra に `alta_osc` というプリミティブがあり、クロック源に使える可能性がある（周波数は不明、R136）。
- **G1-4 実機起動** — 未（ロック前提のため止まっている。open-issues OI-01〜OI-03）。P5 の手順で書き込み → UART ログ → IDE バス動作確認。
- **ロック前提（R177、2026-11-22 の判断）**：6.0 の MCU はロック済みで、純正のバックアップは不可。ERASE は今は行わない（ユーザーの判断事項）。
  - **SWD が要る段階は止まっている**：G1-2 の SWD での CHIPID 確認とバックアップ、G1-4 の書き込み・UART ログ・IDE バス確認（ERASE をするまで SWD が使えない）。
  - **ハードウェア無しで進める分**：AG16K のビットストリームと `board-v60` ローダーのホスト側の検証・シミュレーション、ピン探し（`fpga/pinfind`）の準備、ファームの容量見積もり、NetGD のホストテスト、G2・G3 の PC 側ツール。
  - **ERASE をするなら先に**：純正の更新経路が永久に失われる、実ピンの AG16K ビットストリームが動くまで基板は使えない、予備の基板を推奨（INSTALL.md §6）。

### G2：BBA 経由の SD 書き込み
- **G2-1 設計** — 済：`docs/design/bba-sd-write.md`（Fable 設計、Opus がファーム側の指摘 F1・F2・F4 をコードで確認。R8）。
  方式：FAT32 を持つのは Dreamcast 側アプリ（KOS + FatFs + `g1ata` でセカンダリ IDE ディスクに直接書く）。
  転送はまず T1（dcload-ip の `/pc/` から取得。PC 側はユーザーの Dreamcast-Dev-Tools-for-BBA にプリセットを1つ足すだけ）、
  後から T2（dcload 不要の単体 TCP プロトコル）。確定は記述子の拡張子を書き換える1セクタの書き込み1回で行う。
- **G2-2 ファーム側** — **F1〜F5・F13（R16）と F6〜F8（R38）は実装済み**（実機未検証）。
  F1 書込中はボタン無効、F2 FLUSH CACHE、F3 MWDMA2 の公表、F4 LBA48 の書込の分割、F5 取り出し中のハードリセットで復帰、
  F6 書込セッション（IMAGE_CTL）、F7 MBR 保護、F8 書込データの FNV-1a 照合、F13 機能ビット。
  性能（F9〜F12）は計測後に判断。**未着手**（書込性能、マウント解除・再スキャン、FIFO/DMA の書込経路）。
- **G2-3 コンソール側アプリ** — 実装済み：`tools/netgd-recv/`（KOS + FatFs、R48。指摘 11 項目の修正は R62）。NGTP の受け手は `tools/netgd-t2`（R186）とメニューの `ngtp_srv.c`。2026-11-23 の実機で `netgd-t2`（`T2_NO_DRIVE=1`）は起動の 10〜20 秒後に終わり、ポート 20039 が開かなかった（調査中、open-issues OI-07）。`kos.yaml` で毎回ビルド（R87）。
  マウント時の FAT の読み取りは R68（まとめ読み）と R80（`f_expand` の空き領域の表）で対策済み。
- **G2-4 PC 側送信ツール** — 実装済み：`tools/netgd-send`（T1、R30）。dc_auto 用プリセットは `integrations/dcdevtools/netgd.ps1`。
- **G2-5 実機検証** — 6.0（b4）では R215〜R217 で実機確認（試験ビルド b8sdw2、96 MiB をバイト一致・chkdsk 問題なし）。製品候補 b7v14（R218）の確認の試験が残る（`docs/research/ag16k-b8-bba-sdwrite-plan.md` §12.5）。以下は v5.5 の設計の記録：未（NetGD への書き込みは OI-01〜OI-03 待ち）。転送だけは純正の GDEMU + BBA で計測した：g2x は最高 2,602 KB/s（2026-11-23）、素の KOS の TCP は 16 KiB で約 2 MB/s（R178）、直した TCP は p1・p2 まで通り p3（64 KiB）の途中で終了（調査中、OI-06）。方式（直した TCP か g2x か）は未決（OI-10）。送信 → 保存 → 起動はこれから。

### G3：本家同等 + 高性能
- **G3-1 機能差分表** — 済：`docs/research/gdemu6-and-parity.md`（Sonnet 調査、R7）。
- **G3-2 不足機能の実装** — 差分表から優先度順に。上位5件：
  > 1〜4 は**実装済み**（1〜3 は R14、4 は R27 と R53。実機未検証）。5 は未。
  1. **番号フォルダ方式（`01` = GDmenu）と、設定なしでの既定マウント。** 今は設定がないと空のまま起動する
     （`gdi.rs` `load_default`）。INSTALL.md の「最初に見つけたものをマウント」という記述も実装と食い違っている（Opus 確認済み）。
  2. GDmenu / openMenu が本家に送るイメージ切替コマンドへの対応（NetGD は独自の `0xE0` のほかに `0x52` も対応）。
     **仕様が判明**（openMenu `src/openmenu/src/backend/gdemu_sdk.c`、Opus が原文を確認）：ATAPI PACKET `0x52`。
     `52 82 lo hi` = 番号 N（1〜999、0 = 既定に戻す）をマウント、`52 81 55|44` = 次／前、`52 00` = 8 バイトのバージョン応答
     （ブートローダ版と FW 版、16 ビット単位で転送）。データ転送なしで完了時に INTRQ。メニューは SD を直接読まず、
     メニューディスク内の `OPENMENU.INI` の番号＝SD のフォルダ番号として指定する。切替後は NOT READY → MEDIA CHANGE → READY を
     約 10 秒以内に返す必要がある（openMenu は 20 ms 間隔で最大 500 回再試行）。詳細は `docs/research/web-findings-2026-11.md`。
  3. ボタンでの切替を番号順送りに（今は `GAME.CFG` の `next` を優先し、無ければ番号順。`button.rs`）。
  4. `GDEMU.ini` への対応（`reset_goto`・`open_time`・`detect_time`。R27、R53 で修正。`GDEMU.CFG` の `image=` は電源投入時のイメージを決める）。
  5. SD カードの活線挿抜と、SD からのファーム更新。SD からの復旧は対策 B（`mcu/bootcore`）で準備中。実機は S3 以降（下の「自己更新」節）。
  - トラックが2本の CDI（音声 + データ）でセッション2が返らない問題（D-1）は修正済み（R71・R78・R86）。
  - GDI のファイル名をスペース入りの引用符で書いた場合への対応は済み（R65）。
- **G3-3 性能計測** — 本家の基準値は取れた（R117・R119・R120・R124）：CD_READ 16 セクタずつで約 2,280 KiB/s（32 KB で約 14 ms、イメージの種類によらない）、
  1 セクタのシーク読み 1.3〜3.1 ms、切替から READY まで約 0.34 秒、GET_SCD 形式 1 は約 24 ms。4 回の実行でぶれは 1〜3 %。NetGD の計測は実機（P6）待ち。
- **G3-4 最適化** — 実装済み（R72・R75、`docs/research/g3-read-path.md`。feature `sd-fast`、既定ではオフ）。実機で速度と安定を比べてから既定にするか決める。FIFO 深さ、ATAPI 応答遅延は未着手。

### P5.5：純正 GDEMU の調査（ユーザー + Opus）
- 手順：`docs/research/stock-gdemu-flow.md`（写真 → `tools/gdprobe` → Dreamcast + BBA で実行 → 記録を比較 → LOG・テストに反映）。
- 目的：上流から引き継いだ ATAPI 応答の疑い（D-1〜D-5）の判断材料、`0x52` の実際の挙動、本家の性能の基準値（G3-3）、純正でのデータの完全性。
- 配線不要。純正ファームを壊さないよう、読み取り系コマンドだけを送る。
- 状態：**済**（2026-11-21〜22、R117〜R124）。gdprobe は G1 バスの保護を開ける処理を足して動いた（R117）。試験用 SD は `tools/mksdcard`（`--set variants` で 08・09 も）。
  分かったこと：D-1〜D-5 の答え、`0x52` の切替の SENSE の並びと時間、空フォルダの扱い、純正が受け付ける GDI の形（低密度領域はトラック 1・2 だけ、高密度領域はトラック 3 から。R121・R122）、
  IDENTIFY PACKET は 80 バイトの GD-ROM 形式（R124）、本家の速さ。残り：CD 音声の再生まわり（許可リストに無い）。同じフォルダへの再切替と窓の外の DEVICE RESET は R159 で確認済み。
  KOS 部分の初回ビルドと `switch=off` の 1 回目で確かめる（R31）。

### P6：実機検証ループ（ユーザー + Opus）
- 書き込み → UART/RTT ログ取得 → 解析 → 修正。G1-4・G2-5・G3-3 はここで回す。
- 状態：**未実施**（NetGD が実機で動いていないため。2026-11-23 までの実機の実行はすべて純正 GDEMU の上）。上の「実装済み」はすべてここで初めて確かめる。
- 既知の要確認：上流で報告されていた IDE バスのビット化け（バスタイミング）。F5 の前提（書き込み中に Dreamcast が RSTn を動かさないこと、R16）。
  書き込み中の FWS=6 の必要性（正誤表 46.1.1.3、R59）。

## モデルの役割分担

| モデル | 役割 | 担当 |
|--------|------|------|
| **Opus 5.5**（メイン） | 統括・設計判断・レビュー・難所 | 計画、全成果のレビューと統合、P6 のログ解析とタイミング系デバッグ。作業の割り当ては LOG の表（R23・R34・R47・R51・R63） |
| **Fable 5.2** | 独立した設計の深掘り・レビュー | G2-1 の設計書（R8）、G1 の移植設計（R32）、対策 B の設計（R54）、`netgd-recv` のレビューとマウント時間（R62・R63）、2E のビットストリーム置き場（R63） |
| **Sonnet 5.5** | 実装・調査 | P2 CI（済）、P4 切り出しとテスト（済）、G1-1 調査（済）、G3-1 差分表（済）、G2-2〜4 の実装、G3-2 の実装、自己更新の対策 A と対策 B の S0〜S2、R63 の調査（AG16K のツール、SD 読み込み、FAT の試験、GDI の引用符） |
| **Haiku 5.5** | 機械的・定型作業 | P1 ドキュメント（済）、FPGA の docstring（R25）、CI の Python テスト（R47）、P3 警告掃除、P5 改名、この計画書の更新（R51・R63） |

進め方：ファイルが重ならない作業は並行してサブエージェントに渡し、Opus がレビューしてからコミットする。
実機が必要な工程（G1-2、P5.5、P6）はユーザーの作業を待つ。

## 上流から引き継いだ ATAPI 応答の疑い（Fable のデバッグで判明、`docs/research/LOG.md` R11）
仕様（Sega SPI v1.30）や Flycast と食い違う点。実機（純正 GDEMU または実ドライブ）と比べるまで挙動は変えない。
直すときは `common/discimg` のテストを先に更新する。
- **D-1（高、修正済み）**：トラック2本の CDI で REQ_SES(2) が ABRT していた。CDI のセッション情報で REQ_SES と起動領域を決めるよう修正（R71・R78・R86）。純正（R117・R119）もトラック 2 本の CDI でセッション 2 を返すことを確認。
- **D-2（中、修正済み・NetGD の実機は未確認）**：GET_SCD format 1 を BCD/MSF で返していた。純正（R117）は絶対位置をバイナリ FAD で返すので、相対・絶対ともバイナリにした。
- **D-3（中、一部修正・実機未確認）**：REQ_STAT のバイト1上位に SECNR と同じディスク形式を入れた（CDI = 0x2 は純正 R117 と一致、GDI = 0x8 も純正 R119 と一致）。下位（純正は 0xF）は R125 で対応中。CDB のバイト2（開始アドレス）は未対応。
- **D-4（決着、変更なし）**：GDI の REQ_SES はセッション数 1。純正も 1（R119）で、Flycast の 2 とは違う。NetGD のままでよい。
- **D-5（低、一部修正）**：CDI の pregap の扱いは R36 で修正（`start_lba + pregap - 150`）。GET_SCD format 0 の R〜W ビット（純正は Q = 0x40・ほか 0）と REQ_SES のバイト0（= ドライブ状態）は R117 に合わせて修正（実機未確認）。CDI の lead-out・lead-out の CTRL は R117 の CDI で純正と一致。GDI の lead-out は、純正が最後のトラックの本当の終わりを返す（R119・R123 の D1）ので、R125 で純正に合わせる（R45 の 8 で lead-out の影響を訂正）。
- **A-1（低、R127・R131 で静的に見積もり済み）**：2E のスタックは 7,536 B（release）/ 7,128 B（release-z resident）。R11・R21 の数字は呼び出し側を含まない値だった。
  R131 の削減後、最も深い経路は 5,200 / 4,800 B、余裕は約 2.2 KB。実機での最高水位の測定はまだ（機能 `stack-hw` で読める、R133）。以下は元の記述：GDI パース中のスタックが増えた（R11 で約 140 バイト、R21 でマウント経路の最深部が約 +200 バイト）。
  2E のスタックは約 7.9 KB、マウント経路で約 5.1〜5.3 KB を使う。溢れるかは実機またはスタック解析で確かめる。
- 仕様と一致した点（R11）：TOC エントリのニブル順、first/last エントリ、CDI の area 1、Standby 時の FAD 0x96、オーディオステータス値。

## 自己更新（`0xF9`）の安全性（LOG R37・R46・R54・R58〜R61）
- 失敗すると SWD でしか戻せない（電源断、型番違いのイメージ、検証前のリセット）。判断は LOG 末尾の判断の記録（2026-11-20、D1〜D7）。
- **対策 A（実装済み、R46）**：型番照合、ベクタ検査、ページ0を最後に書く、検証後のみリセット、FWS=6、ロックの確認、2E で EFC1 に触れない。
  型番違い・壊れたイメージ・化けは防げるが、**転送中の電源断などで起動不能になる窓は残る**。
- **対策 B（推奨を承認、設計 `docs/design/fw-bootloader.md`、R54）**：8 KB の常駐部（ロック領域 0）＋ SD からの復旧（カードのルートの `NETGD.OGF` を HSMCI と FAT32 で読む）。
  - S0 `mcu/bootcore`（実装済み、R58。R59 の指摘を R61 で修正）：`no_std` の純粋ロジック、FAT32 リーダー、形式 3 の解析、SD 復旧の状態遷移、電源断の総当たり。ホストテスト 60 件。
  - S1 OGFW 形式 3（実装済み、`575d5d2d`）：`tools/fwimage`・`fwupdater`・`netgd-fwupd` で共通のベクタ。今の基板は形式 2 のまま、形式 3 は feature `resident` のときだけ。
  - S2 アプリを 0x82000 にリンクする feature `resident`（実装済み、`e6f12cff`、R60）：VTOR、クロックの冪等化、CI で両配置。`resident` のビルドではアプリ内更新の武装を拒否（S5 まで。R60）。
  - **S3 以降は実機が要る（未着手）**：常駐部の実機での割り込み・クロック、SD 初期化、ロックと EWP の両立、FPGA の遅れを Dreamcast が許すか。
    S3 のロック前の条件（R59 の 7）：mksdcard・mkfs.fat・Windows のフォーマットのイメージで FAT を試す。
    実機で確かめる項目（R59）：書き込み中の FWS=6、FLOCKE・FCMDE の読み方、4E の GPNVM2、6.0 のボタンのピン、GLB の引数 0x20 の動作。
- **残る未決**：6.0 のボタンのピンと LED の表示（D6 で保留）。SWD なしで移行するイメージは作らない（D3）。
- ホスト側のツールは揃っている：`tools/fwimage`（形式 2・3）、`tools/netgd-fwupd`（BBA 経由の送信。実機未検証）。
- **6.0（b4）の BBA 更新（設計 A、R212、実装はホストまで）**：SD に置いた詰めた `NETGD.OGF`（`fwimage.py fill`、114,688 B）を `tools/netgd-ogfput`（dcload-ip）が b4 の `0xE0` 副命令でその場で上書きし、画面の確認で APPLY（R211 の要求＋リセット）。計画と実機試験 P4 は `docs/research/ag16k-b8-bba-update-plan.md`。
- **6.0（b4）の BBA 経由の SD 書き込み（設計 A、R215。R217 で試験ビルド b8sdw2 が実機で 96 MiB を 2 分 19 秒・バイト一致・chkdsk 問題なし。R218 で製品に既定で入れた＝製品候補 b7v14、普段の遊びと電源断の実機確認待ち）**：鍵つきの `E0 10` ARM の間だけデバイス 1 を SD 全体の ATA ディスクにし、`tools/netgd-recv`（FatFs + KOS g1ata）がファイルを書き、最後にファームの VERIFY で確かめ、DISARM 後に Dreamcast をリセット。許可リストで MBR・VBR・`NETGD.BIT`・`NETGD.OGF`・マウント中のイメージを守る。計画と実機試験 P4 は `docs/research/ag16k-b8-bba-sdwrite-plan.md`。

## 将来の地雷メモ（レビューで判明）
- slot 0・5・19 の3件は FPGA とファームの両方で対処した（`docs/design/mcu-fpga-handshake.md`、スロットの説明は `docs/AddressMapMCU.md`）。
  **シミュレーションとビルドで確認しただけで、実機では未確認。新しい動作は `out/OpenGDEMUCore.v` からビットストリームを作り直してから有効**（同梱の `OpenGDEMU.rbf` は R103 で R105 のもの（番号つき ack と Status）に差し替え済み。古いビットストリームでは新しいファームも従来どおりに動く）。
  - slot 0：`ack_command` はコマンドの番号つきで ack する。取り込みより後に来たコマンドの COMMAND_PEND は消えない（R89 A-c の残り）。
  - slot 19：書き込みにビットごとのマスク（bit 12:8）。ファームは DMA モードと PIO フロー制御をまとめて1つの「転送モード」として書き（転送は DMA か PIO のどちらかなので、片方を立てるともう片方が消えるのは意図した動作）、FPGA が持つ PKT_PHASE には触らない。
  - slot 5：MCU からの書き込みは下位バイトだけ。`set_irr` は上位バイト（LBA48 の前回値）を消さない。
- `ide_device.py` 845 行付近の「Layout」コメントと、`ide.rs` の `read_fifo_depth` のコメント（256 と 1024）。R88 で修正中。
- 2E のフラッシュ：`resident,sd-fast` で、512 B の境界までの空きは 348 B（R100）。機能を足すときは、`release-z` のプロファイル（R98）か `docs/research/flash-budget-2e.md` の削減案を先に入れる。
