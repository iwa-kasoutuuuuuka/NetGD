# B7：純正 GDEMU 5.20 との差（実用の観点）と次の計画

2026-12-02、Opus。対象は build/netgd-b4 の製品ファーム（feature `b4`、b6v7 + v55r。runs §42〜§47）。
純正の動きは**このリポジトリの調査記録だけ**から書く（LOG の R 番号、`stock-gdemu-flow.md`、`docs/research/probe-records/`、`common/discimg` の純正モデル）。純正ファームのコードは見ていない。
今まで実機で動かしたのは自作・試験用のディスクと GDmenu / dcload-ip だけで、市販ゲームは未実行。

## 0. 要点

- 一番大きい差は**読み込みの速さ**（純正の約 1/5）と、**ボタンの役目**（純正は次のイメージ、NetGD は止まる）。どちらも市販の大きいゲーム・複数枚組で効く。
- B7 の最初の版 **b7v0** で入れたもの（§3）：
  1. **窓の読み込みを CMD18（複数ブロック）に**：2048 B のトラックは連続するセクタを 1 回の CMD18 で、2352 / 2336 B のトラックは 1 セクタ 1 回の CMD18 で（以前は 1 セクタ 4〜5 回の CMD17）。失敗したら以前の CMD17 の道で読み直す。
  2. **待機中の REQ_STAT / GET_SCD をヘッドの位置で答える**（純正 R130・R172〜R179）。拒否された CD_READ もヘッドを開始 FAD へ動かす（R172）。
- 試験の ELF：`tools/pinfind/out/b7v0-d01q.elf`（フォルダ 01、自動静止 600 s、NOP auto、v55r を期待）。

## 1. 差の一覧（ユーザーにとっての価値とリスクの順）

価値：市販ゲームをふつうに遊ぶのに効く度合い。リスク：入れたときに今動いているもの（GDmenu・GD / MIL-CD の起動・CD-DA）を壊す度合い。手間：S（1 日未満）・M（1〜3 日）・L（それ以上）。

| # | 項目 | 価値 | リスク | 手間 | b7v0 |
|---|---|---|---|---|---|
| 1 | 読み込みの速さ（DMA の大きな読み、ストリーミング） | 高 | 中 | M〜L | 一部（CMD18） |
| 2 | ボタンで次のイメージ（複数枚組） | 高 | 中 | M | — |
| 3 | 切替の窓（`52 82` の「ディスクなし → 準備中 → UA」） | 中〜高 | 中 | M | — |
| 4 | GDEMU.ini・`reset_goto`・Dreamcast のリセット | 中 | 低〜中 | S〜M | — |
| 5 | イメージの形・フォルダ（断片化、名前、桁数、GDI / CDI の種類） | 中 | 低 | S〜M | — |
| 6 | CD_READ の変種（MSF、生セクタ、Form 2、CD_READ2、PIO 17 セクタ以上） | 中〜低 | 低 | M | — |
| 7 | 常駐部（ブートローダー）と SD・BBA からの更新 | 中（運用） | 高 | L | — |
| 8 | 堅牢性（SD の誤り、止まったあとの復帰、DEVICE RESET の再検出） | 中 | 中 | M | b7v13（実機未確認） |
| 9 | REQ_STAT / GET_SCD の位置・インデックス | 低〜中 | 低 | S | **済** |
| 10 | プリギャップの読み込み（0 のセクタ） | 低 | 低 | S〜M | — |
| 11 | IDENTIFY PACKET（0xA1） | 低 | 低 | S | — |
| 12 | `0x52` の他のサブコマンド（openMenu） | 低〜中 | 低 | S〜M | — |

## 2. 項目ごと

### 2.1 読み込みの速さ

- **純正**：CD_READ 16 セクタ（PIO）64 回で **2,279 KiB/s**（1 回 13.9〜16.5 ms）、1 セクタのシーク読み 1.3〜3.1 ms、情報コマンド 17〜33 µs（R119・R124、4 回のぶれ 1〜3 %）。
- **NetGD**：GD の 1ST_READ 99 セクタ（202,752 B、1 回の DMA）が **469 ms ≈ 430 KB/s**（runs §41.1、b3v3。B4 も同じ道）。純正の約 1/5。
  - 流れは全部直列：SD から窓へ（`b4_card.rs:854` `win_load`、b6v7 までは 1 ブロック 1 回の CMD17、12 MHz・4 ビット）→ SMC + DMAC で FIFO へ（`b4_srv.rs:1502` `dma_inner`、1 回 4,080 語）→ ホストが空にするのを待つ → 次。SD の読みと押し込み・ホストの引き取りが重ならない。
  - PIO の CD_READ は 1 回 16 セクタまで（`run6h.rs:641`）。
- 効くところ：ロード時間（5 倍）、FMV・音声のストリーミング（Sofdec など。間に合わないと止まる・飛ぶ）。速さに頼る市販ゲームは未確認だが、純正が 2.2 MB/s 出ている以上、それを前提に作られたゲームがあっても不思議はない。
- 計画：
  1. **b7v0（済）**：窓を CMD18 で読む（§3.1）。
  2. 測る：`PF b4 r`（RTT）の `sd_us`・`push_us`・`drain_max_us`・`first_us`・`empty_us` で、1 チャンクの内訳を実機で出す（記録の欄は B3 からある）。今は推定しかない（SD 約 7 ms・押し込み約 1.4 ms・残り約 10 ms / チャンク）。
  3. SD を 24 MHz に（主ファームの v5.5 は 24 MHz で CMD18。6.0 の SD の線は B1 の 12 MHz しか実機で通していない）。
  4. 重ね合わせ：ホストが FIFO を引き取っている間に次のチャンクを SD から読む（窓を 2 面に。SRAM1 は b7v0 で 15,108 / 16,128 B 使用なので、窓の面を減らすか NFC SRAM を使う）。主ファームの見積もりで約 +50 %（R72）。
  5. 目標：1ST_READ 99 セクタ 150 ms 以下（純正の速さなら約 90 ms）、16 セクタの読み 1 回 20 ms 以下。
- **実機の内訳（b7v5 の調べ、R209）**：記録は `PF b4 r`（23 語：K, RES, FAD, CNT, PUSHED, NCHUNK, NSMC, NBB, T, TARM, TEND（ms）, FIRST_US, EMPTY_US, SD_US, PUSH_US, DRAIN_MAX_US（us）, CRC, W0, D15, H24, H25, NSKIP, LVBAD）。
  - b7v2 の MvC2（GDI、2352 B、`b7v2-rtt.log`、us の欄が生きている唯一の記録）：大きな読み 22 本（≥ 16 セクタ）で 7.6 MB / 12.7 s = **587 KiB/s**。満杯のチャンク（4,080 語 = 8,160 B）1 つが **13.5 ms**：SD 2.86 ms（21 %）、SMC + DMAC の押し込み 0.69 ms（5 %）、ホストの引き取り（arm → 空）0.65 ms（5 %、`DRAIN_MAX_US` 649、ホスト側は約 12.5 MB/s で律速ではない）、**残り約 9.3 ms（69 %）は測っていない時間**。
  - その 9.3 ms は**チャンクの CRC-32**（`run6e::crc_word`、1 語 16 回のビット演算、呼び出し 1 回ずつ、flash の待ち。逆アセンブルで約 210 サイクル/語 ≒ 2.2 us/語、4,080 語で約 9 ms）。押し込みの後・arm の前に直列に計算していた。1 セクタの DMA 読み（1,024 語）も 3.57 ms = SD 0.78 + CRC 約 2.3 + 押し込みなど約 0.5 で同じ係数。小さな読み（8 セクタ 27 ms）も同じ形。
  - 1 本の読みの前（take → arm）は 12〜14 ms ＝ 最初のチャンクの SD + 押し込み + CRC。
  - b7v3 / b7v4 の記録（`r1.log`・`r2.log`、Crazy Taxi の GD = 2048 B）は us の欄がすべて 0：probe-rs のセッションが DEMCR を 0 にし CYCCNT が止まっていた（sweep 9 で見たのと同じ現象、`pinfind.rs` の `tb`）。ms の欄だけで見ると 1 チャンク **13.0 ms**（257 本中 244 本が 13 ms）、1ST_READ FAD 548433 × 717 が 2.61 s = 550 KiB/s。2048 B のトラックでも同じ約 9 ms の CRC が入っている。GDmenu の 1ST_READ（CDI 2336 B、FAD 181 × 292）は 45 ms/チャンク（3.3 s）で、CRC 以外にも遅いところがある（us が無く未分解、b7v5 の `PF b4 rt` で測る）。
  - ホストの間（前の読みの DMA off → 次の CD_READ の take）：ロード中のまとまり（間が 200 ms 未満の連続）で、MvC2 は壁時間の 8〜15 %（大半が 2〜16 ms、GET_SCD を挟むと約 66 ms = 4 フレーム）、Crazy Taxi は 18 %（20.7 s のうち 4.0 s）。ゲーム中の 8 セクタの読みは約 350 ms ごと（ゲームの都合、変えられない）。
  - **結論**：今の速さを決めているのはファームの CRC（読みの時間の約 2/3）。SD は約 1/5、押し込みとホストの引き取りは各 5 %。ホストの待ちは読みが速くなるほど割合が増えるが、今は主因ではない。
- **b7v5（R209）**：CRC を表引き（`psload::b7::crc_words`、256 語の表、約 24 サイクル/語 ≒ 1 ms/チャンク）にし、arm の後、ホストが FIFO を引き取っている間に 256 語ずつ計算（`CRC_SLICE`、レベルの読みの合間）。残りは次の SD 読みの前に。値は同じ（ホストテストで照合）。見込み：1 チャンク 13.5 → 約 4.9 ms（2352 B）、全体で **約 1.6 MiB/s**（MvC2 の記録から 587 → 約 1,610 KiB/s、Crazy Taxi 550 → 約 1,370 KiB/s。ロードのまとまり：MvC2 5.6 s → 約 2.3 s、Crazy Taxi 20.7 s → 約 10.6 s、ホストの間はそのまま）。`NETGD_B7_RD=v4` で b7v4 の道（直列のビット演算の CRC、時間だけ測る）。
  - 読みごとに `dwt::on()`（CYCCNT を戻す。probe のある実機の記録でも us が出る。H_START / H_STALL・DMAC の 1 片の上限・gather のガードも probe のある時に効くようになる＝製品と同じ）。
  - SD 24 MHz は `NETGD_B7_SD_HZ=24` のスイッチだけ（既定 12 MHz、6.0 の SD の線は 24 MHz で未確認）。2352 B で SD 2.86 ms/チャンクのうち約 0.8 ms が縮む見込み。
  - 実機の試し方（b7v5-d01q、SD はそのまま）：(1) 電源投入 → GDmenu（01）：`PF b4 b7 v5 rd=v5 sd_hz=12000000`、GDmenu の 1ST_READ（FAD 181 × 292）の `PF b4 rt`（b7v4 は 3.3 s、`sd` と `other` でどこが遅いか）。(2) 12（gd_b0hello）：1ST_READ FAD 549201 × 99 の `rt`（`us`、b6v7 は約 470 ms）と CRC の一致。(3) 16（Crazy Taxi）：1ST_READ FAD 548433 × 717 の `rt`（b7v4 の `r2.log` は 2,606 ms・550 KiB/s）と FAD 497749〜 の 32 セクタの読み（b7v4 は 1 本 115〜118 ms）。(4) 17（MvC2）：ロードの `rt` の `kibps`（b7v2 は 581〜594）、ゲーム中の 8 セクタの読み（`PF b4 r` の TEND - T、b7v2 は 27 ms）、止まらないこと。各回の `PF b4 tp`（`kibps`・`crc_out`・`worst`）と `PF b4 sdt`（`trips=0`）、`PF b4 sdm fallback=0`。比べるなら `NETGD_B7_RD=v4` のビルドで同じ手順（`crc_out` が約 9 ms × チャンク数になるはず）。
  - 次（SD と引き取りの重ね合わせ）：b7v5 の後の 1 チャンクは SD 約 2.9 + 押し込み 0.7 + 引き取り 0.65（CRC はこの中）+ 残り約 0.5 ms。重ねて隠せるのは引き取りの 0.65 ms（約 13 %）だけで、窓の 2 面目（10 KB、SRAM1 の空きは約 1 KB）が要る。先に 24 MHz の方が効く。
- **R223（`feat/read-speed`、実機未確認）**：b7v6 の実測（24 MHz、Crazy Taxi の 32 セクタの読み）は 1 チャンク 3.70 ms ＝ SD 1.82 + 押し込み 0.62 + 引き取り待ち 0.66（中は CRC）+ 待ちの外の CRC 0.58。上の「窓を 2 面に」は不要だった：チャンクは arm の時点で全部 FIFO にあり、窓は空いている。`NETGD_B8_RD=v7`（arm の直後に次の窓を先読み、CRC は押し込みの間）/ `v7n`（CRC なし）、既定は `v6`。見込み：32 セクタの読み 1,920 → 約 2,310（v7）/ 約 2,870 KiB/s（v7n）。次は CMD18 1 本の固定費（約 1.1 ms/チャンク、`PF b4 sdt` の `ph_sum` で測る）。内訳・案の評価・A/B の手順は [read-speed-r223.md](read-speed-r223.md)。
- 実機の試し方（市販データなし）：GDmenu から gd_b0hello（フォルダ 12）を選び、`PF b4 r` の 1ST_READ（FAD 549201×99）の `tend - tarm` と CRC。dcload-ip から gdprobe を送り、`52 82` で mksdcard の 03（GDI）に切り替えてスループット試験（`TP_*` 行を `stock_20261122_08_identify.txt` の 2,279 KiB/s と比べる）。

### 2.2 ボタンで次のイメージ（複数枚組）

- **純正**：ボタンは番号順に次のイメージ、最後の次は 01（LOG R10 の web 調査。実機ではまだ押していない）。切替は §2.3 の窓を通るとみられる（`52 82` では R155 で確認）。
- **NetGD**：応答中のボタンは**止まる**（`b4_srv.rs:456` `quiesce_check` → `AB_QUIESCE`、A-1 の安全装置）。
- 効くところ：ゲーム中の「ディスク 2 を入れてください」。GDmenu は使えない（BIOS からやり直しになる）ので、ボタンだけが頼り。
- 計画：ボタンを `Gd::Next` と同じ切替に（`gd_target`、`run6h.rs:557`）、ただし §2.3 の窓つき。止める役目は「長押し 3 s」に移す。窓の中で SD を読むので、データ相の外でだけ。
- b7v3（R207）：実装した。短い押しで次の番号のイメージ（`psload::b7sw`、§2.3 の窓 500 + 250 ms と UA 6/28/00）、3 s の長押しで以前の止まり。`NETGD_B7_BTN=quiesce` で以前のまま。`52 82` の道は変えていない（§2.3 の窓は `52 82` にはまだ付けていない）。**実機未確認**。
- 実機の試し方：フォルダ 11（音声だけの CDI）と 12（gd_b0hello）を並べ、BIOS の本体メニュー（オーディオ CD の画面）でボタン → 本体がディスクの入れ替えを見て GD の起動（または画面の切り替え）になる。RTT の `PF b4 gd`。

### 2.3 切替の窓（`52 82`・ボタン）

- **純正**（R119・R129・R155・R164）：`52 82 n` はすぐ完了（0x50）、そのあとコマンドなしでも SECNR が約 3 ms で 0x06、`open_time`（既定 150 ms、キーなし 500 ms・R135）で 0x00、さらに `detect_time` で形式|1。その間は TUR などに 2/3A/00 → 2/04/01、次の TUR が UA 6/28/00、そのあと READY。DEVICE RESET は検出からやり直す（`detect_time` の間 2/04/01）。同じフォルダへの再切替は何もしない（R160）。
- **NetGD**：その場で読み直して GOOD（`b4_srv.rs:920` `gdemu_switch`）。窓も UA もない。DEVICE RESET は署名を出すだけ（`b4_srv.rs:1199`）。
- 効くところ：ディスクの入れ替えを UA や状態で見るゲーム・openMenu。GDmenu は切替のあと BIOS をやり直すので今のままでも動いた（runs §44）。
- 計画：`common/discimg` に純正の窓のモデルがある（`ide.rs` にも実装、R126・R148 `f0dccd36`・R164）。psload に純粋な状態機械として移し、ホストテストで `discimg` と照合。SECNR の書き直しは今の `secnr_check` の道で。
- 実機の試し方：dcload-ip + gdprobe の `SW_POLL`（`52 82` のあとの SENSE の並びと READY までの時間）を純正の記録（`stock_20261122_10_ini-600-300.txt` など）と `compare.py` で比べる。

### 2.4 GDEMU.ini・`reset_goto`・Dreamcast のリセット

- **純正**：`reset_goto` は電源投入時・リセット時に読むフォルダ（R129。起動できないフォルダにするとメニューが出ない）。`open_time`・`detect_time` は §2.3 の窓の長さ。キーが無いと 500 / 250 ms（R135）。存在しない番号への `52 82` は 01（R128・R129）。
- **NetGD（B4）**：GDEMU.ini を**読まない**。起動のフォルダはビルド時の `NETGD_B4_DIR`（`b4.rs:64`）か GPBR5。DC_RSTn の立ち下がりは数えるだけ（健康診断）。
- 分かっていること：GDmenu がゲームを起動する流れでは DC_RSTn は 0 回（`tools/pinfind/out/b5-10-ram.txt` の語 17 = 0）。なので「DC_RSTn でフォルダ `reset_goto` に戻す」を入れても GDmenu からの起動は壊れない見込み。ゲーム中のリセット（A+B+X+Y+Start、`arch_reboot`）で DC_RSTn が出るかは未確認（LOG の G2 の項で残っている問い）。
- 計画：(1) 実機で確かめる：gd_b0hello を起動してから本体のリセット操作をし、記録の語 17（DC_RSTn | SRST << 16）を見る。(2) GDEMU.ini を `common/gamecfg::ini` で読む（`reset_goto` を起動のフォルダに、窓の時間）。(3) DC_RSTn で `reset_goto` に切り替え（窓つき）。
- 手間：S（読むだけ）〜M（リセットの扱い）。
- b7v4（R208）：実装した。起動時にルートの GDEMU.ini を読む（最大 4 KB、どんな中身でも止まらない。無ければ b7v3 のまま）。窓の長さはビルドの `NETGD_B7_OPEN_MS` / `NETGD_B7_DETECT_MS` ＞ `open_time` / `detect_time` ＞ 500 / 250 ms（150〜5,000 に寄せる）。電源投入時のフォルダは GPBR5 ＞ `reset_goto`（1〜99、読めなければビルドのフォルダ）＞ `NETGD_B4_DIR`（無ければ 01）。応答中の DC_RSTn の立ち下がりで `reset_goto` に窓つきで戻す（`NETGD_B7_RESET_GOTO=1` が既定、ini に `reset_goto` があり起動のフォルダが GPBR5 でないときだけ、同じフォルダなら何もしない）。`52 82` / `52 81` は変えていない（`52 82 0` も GPBR5 / ビルドのフォルダのまま）。規則は `psload::b7ini`。**実機未確認**（(1) のリセットで DC_RSTn が出るかも、この ELF の `PF b4 rstn` で見られる）。

### 2.5 イメージの形・フォルダ

| | 純正（記録） | NetGD（B4） |
|---|---|---|
| GDI | 低密度がトラック 1（データ）・2（音声）、高密度がトラック 3 から、の形だけ受け付ける（R121・R122）。2048 / 2352 B | 2048 / 2352 B（`run6h.rs:283`）、3 トラック以上（`run6h.rs:303`）。名前は **128 B まで**（`discimg::MAX_NAME`、R86 から。長い名前は VFAT の長い名前で探す、`fat.rs` `lookup`。上の「32 B」は R82 当時の古い記述だった、R213） |
| CDI | mksdcard の CDI・GDmenu・dcload-ip（R119〜R122） | v3 / v3.5 だけ（`discimg/src/cdi.rs:20-21`、v2 は拒否）。2048 / 2336 / 2352 B、Mode 1 / Mode 2 Form 1 |
| その他 | 未調査（記録なし） | なし（フォルダの最初の `.GDI`、無ければ最初の `.CDI`、`b4_card.rs:373`） |
| フォルダ | 番号 2〜4 桁（R10 の web 調査） | **R213 から 01〜9999**（2〜4 桁、先頭ゼロ可、`discimg::slot::number_of`）。b7v6 までは 01〜99 の 2 桁だけ |
| 断片化 | 問題の報告なし | **R213 から上限なし**（`fatmap::extent::ChainMap<32, 64>`）。b7v6 までは 32 の連続領域を超えるトラックは読めなかった（`TEXT: Vec<Extent, 32>`） |

- 計画：(1) 断片化：`fat.rs` の `lazy-extents` の窓を b4 でも（または 32 → 64、RAM 約 256 B）。市販の 1 GB のトラックは、使い込んだカードで 32 を超えうる。(2) 3〜4 桁のフォルダ（GDmenu の一覧の上限 99 行には注意）。(3) GDI の名前 32 B 超。
- 実機の試し方：mksdcard で作る GDI の変種（`06_gdi-variants` と同じ）、わざと断片化させたトラック（PC で小さいファイルを挟んでコピー）で gd_b0hello を起動し CRC を見る。
- **R213（B7 項目 5、実装済み・実機未確認）**：
  - **断片化**：トラック（データ用 `TMAP`・CD-DA 用 `AMAP`）の地図を `fatmap::extent::ChainMap<32, 64>` に。起動後最初の読みでチェーンを 1 回たどり、最初の 32 連続領域（窓）と 64 個の目印（ファイルの `stride` クラスタごとのクラスタ番号、4 B ずつ）を持つ。**32 領域以下のファイルは今までと同じ**（全部が窓に入り、以後 FAT を読まない）。それより多いファイルは、窓の外の読みで、その位置の手前の目印から FAT をたどって窓を詰め直す（目印から読みの位置まで最大 `stride` クラスタ、そこから 32 領域、最大 2,048 クラスタ先まで）。1 GB・32 KB クラスタなら `stride` = 512 クラスタ = FAT 4 セクタ。後ろへのシークも同じ上限（主ファームの `Window` は先頭からたどり直す）。FAT の 512 B は詰め直しのときだけのスタック（`map_build` / `map_miss`）、窓に当たる読みの道は変わらない。RAM：`TMAP` 552 B（SRAM1、残り 472 B）、`AMAP` 552 B（.bss、以前の `TEXT` + `AEXT` 512 B と差し引き、フォルダの変更と合わせて SRAM0 の静的領域は +52 B）。`NETGD.BIT`（16）・GDI の本文（16）・`NETGD.OGF`（16、設計どおり）は変えていない。ログ：`PF b4 map cl= size= runs= stride= (fragmented: windowed)`（32 領域を超えたファイル）、要約に `PF b4 map builds= frag= miss= miss_fail= miss_us=`。詰め直しの時間は b7v1 の遅さの判定から除く（`b7::gather_card_us`）、FAT たどりの間も心拍を打つ（Sonnet のレビュー）。
  - **フォルダ**：番号フォルダは 8.3 名が 2〜4 桁の数字（拡張子なし）のディレクトリ、01〜9999。`01` と `001` のように同じ番号が 2 つあればディレクトリ順で先のもの。`52 82 n`（n 番目）・`52 81`（次 / 前）・ボタン・`reset_goto`・`NETGD_B4_DIR`（1〜4 桁）すべて。`run6h::gd_target` は番号を 1 つずつ聞く（最大 9,999 回ルートを読む）のをやめ、ルートを 1 回読んで近い 16 個（`GdNear`）を集め、存在するフォルダだけ中身を見る。01〜99 だけのカードでは答えは同じ（旧テストをそのまま通す）。GPBR5 の 7 ビットの欄は 1〜127 を受け付ける。記録の語：`P_DISC` は 256 以上の番号の上位を bit 9〜14 に（`p_disc`、255 以下は同じ語）、`P_GD`・`TR_C52`・`FR_BTN` の番号は 255 / 127 で飽和。
  - **長い名前**：R86 から 128 B まで対応済み。R213 では試験だけ足した。
  - 試験（ホスト）：`fatmap/tests/extent.rs`（`ChainMap` 6 件）、`fatmap/tests/b7_long_frag.rs`（FAT32 イメージ、フォルダ 0150、33〜128 B の長い名前、1 ブロック 1 領域）、`psload/tests/b7_frag.rs`（合成 FAT32、2〜1,000 領域の 2048 / 2352 B トラックを `gather_sectors` で 1,500 回ずつ読み全バイト一致、読みが領域をまたがない、窓に収まるファイルは FAT を読まない、詰め直しの FAT 読み回数の上限）、`psload/tests/run6h.rs`（3・4 桁、画像なしのフォルダ、300 フォルダの n 番目とルートの読み回数、`GdNear`）、`tools/mksdcard/tests/test_fragcopy.py`。
  - 大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096）：イメージ 97,280 → **99,328 B**（使用 97,156 → 99,140、上限 114,176、レビューの修正込み）。

#### R213 の実機試験（手順）

PC で用意するもの（SD はいつものカードでよい。消すのは作ったフォルダだけ）：

1. **断片化**：`python tools/mksdcard/fragcopy.py <gd_b0hello のフォルダ> E:\150 --chunk 32768`（3 桁のフォルダも兼ねる）。各トラックが「チャンクの数」くらいの連続領域になる（トラックの大きさ ÷ チャンクが 33 以上になるように選ぶ。小さいトラックなら `--chunk 4096`。チャンクはカードのクラスタ以上が望ましい）。市販ゲーム（例：Crazy Taxi）も同じ手順で `E:\0151 --chunk 262144`（1 GB なら約 4,000 領域）。ツールは書いたあと SHA-256 で照合し、詰め物のファイルは最後に消す。
2. **長い名前**：`python tools/mksdcard/fragcopy.py <gd_b0hello のフォルダ> E:\0152 --long-names`（トラック名が 50 B 前後になり、`.gdi` も書き換わる。断片化も同時）。
3. GDmenu の一覧を作り直す（PC の GDmenu Card Manager などで。150 / 0151 / 0152 が並ぶこと）。

実機で見ること（R213 の ELF、RTT）：

- 起動して GDmenu から 150 を選ぶ：`PF b4 gd ... to=150 ok=true`、`PF b4 gdi r=0 dir=150`、最初の読みで `PF b4 map cl=... runs=<33 以上> stride=... (fragmented: windowed)`。gd_b0hello が最後まで動き CRC が合う（いつもどおりの画面）。
- 要約 `PF b4 map builds= frag=<1 以上> miss=<数> miss_fail=0 miss_us=<数>`、`PF b4 sdt ... trips=0` と `PF b4 sdm ... fallback=0`。`PF b4 sdt` の `g_max` が普段（連続のカード）と大きく変わらないこと（詰め直しは数 ms）。
- 市販ゲーム（0151）：起動・ロードが普段のフォルダと同じくらい（ロード時間を普段のフォルダの同じゲームと比べる）。`miss` が 1 回のロードで数十〜数百なら想定どおり。
- 0152：`PF b4 trk n=.. found=true ... file=NetGD fragmented long track name test (Track 03).bin` が全トラック、起動して CRC が合う。
- ボタン（短押し）で 99 → 150 → 0151 … と番号順に進み、最後から 01 に戻る。GDEMU.INI に `reset_goto=150` を書けば電源投入で 150 が出る（`PF b4 ini eff ... boot=150 src=ini`）。
- 戻し方：作ったフォルダを消すだけ（ファームは書き換えない。前のファームに戻すなら今までの手順）。

### 2.6 CD_READ とコマンドの対応

コマンドの振り分け：`run6h.rs` `plan_h`（パケットの前に D7 の空フォルダ）→ CD_PLAY / CD_SEEK / CD_SCAN は `cdda.rs` `plan_au` → 残りは `run6e.rs` `plan0` の表。

| コマンド | NetGD の答え | 純正（記録）との差 |
|---|---|---|
| ATA NOP 0x00 | CDI なら ABRT、GDI なら GOOD（`NETGD_B4_NOP=auto`） | MIL-CD の起動に ABRT が要る（runs §43） |
| ATA DEVICE RESET 0x08 | 署名・ERROR 1・STATUS 0（`b4_srv.rs:1199`） | 純正は検出をやり直す（§2.3） |
| ATA IDENTIFY PACKET 0xA1 | ABRT（`run6h.rs:676`） | 純正は 80 B（`SE` / `CD-ROM DRIVE` / `6.42`、R124）。自前の名前で返すなら U5 に沿う。使うソフトは未確認 |
| ATA SET FEATURES 0xEF | GOOD（転送モードは無視） | — |
| その他の ATA | ABRT | 純正は未調査 |
| TUR 0x00 / REQ_STAT 0x10 / REQ_MODE 0x11 / SET_MODE 0x12 / REQ_ERROR 0x13 | E2 の表（`run6e.rs:414-428`）。SET_MODE は値を覚えるだけ | REQ_MODE の名前と版は自前（`run6e.rs:145`、U5） |
| GET_TOC 0x14 | 領域 0 / 1、割り当て長（`run6h.rs:357`） | 一致（R125 の D1） |
| REQ_SES 0x15 | セッション 0 / 1 / n（`run6h.rs:403`） | CDI 3 セッション以上の中間は近似（R71） |
| CD_PLAY 0x20 / CD_SEEK 0x21 / CD_SCAN 0x22 | `cdda.rs` `plan_au`（CD_SCAN は GOOD のみ） | CD_SCAN（早送り）は未対応 |
| **CD_READ 0x30** | FAD 指定・ユーザーデータだけ（`fl & 0xF0 == 0x20`）・型は任意 / Mode 1 / Mode 2 Form 1（`run6h.rs:607-615`）。DMA は 65,536 セクタまで、PIO は 16 まで（`run6h.rs:641`）。範囲は 1 トラックのデータの中だけ | MSF 指定・ヘッダ / サブヘッダ / 生セクタ・Form 2 は 5/24/00。純正はプリギャップ（0）・postgap（2,324 B）も返す（R174〜R179、R120） |
| CD_READ2 0x31 | 5/20/00（`run6h.rs:689`） | 純正は未調査 |
| GET_SCD 0x40 | 再生中・**b7v0 から待機中も**ヘッドの Q（`cdda.rs` `reply_c`） | §2.9 |
| 0x70 / 0x71 | GOOD / CHECK 5/20/00（U5・D-1） | — |
| `0x52` | 00（版 5.20.0）、81 55 / 44、82 n（一覧の n 行目） | 他のサブコマンドは 5/24/00（§2.10） |
| その他のパケット | 5/20/00 | — |

- 計画（価値の順）：(1) PIO の 17 セクタ以上（KOS の `cdrom_read_sectors` の PIO が大きい数を出すか未確認。出すなら今は 5/24/00 で失敗）。(2) MSF 指定（変換だけ、S）。(3) Form 2・生セクタ（窓が 2048 B 固定なので M。MIL-CD の動画・XA 音声）。(4) CD_READ2・CD_SCAN は使うソフトが分かってから。
- 実機の試し方：gdprobe の `cdread_flags` を変えて mksdcard の 04 / 05（CDI Mode 2）を読む。純正の記録（R119・R176・R179）と比べる。

### 2.7 常駐部（ブートローダー）

- 進捗まとめ §5 の「常駐部」は、**0x80000〜0x82000 の常駐部（復旧・更新・起動の報告）と 0x82000 に置くアプリの組**のこと（LOG R60 の feature `resident`、R79 の取り決め `docs/design/resident-app-contract.md`、R83 の `resident.rs`：GPBR0 / 1、`request_recovery`、`NGAP` / `NGAX` の記述子、`.image_crc`）。
- **B4 はこれを使わず 0x80000 に単独で書いている**（`ag16k-b4-plan.md` §0）。更新は Pico の SWD だけ。
- 純正：SD の `GDEMU.FW` で更新できる（R10 の web 調査）。
- 計画：b4 を `resident` でリンク（0x82000）、常駐部を 0x80000 に。更新の経路は SD（ファイル）か BBA（セカンダリの 0xF9、`fwupdate.rs`）。書き損じは SWD で戻せるが、配る形にするには必須。手間 L、リスク高（ユーザーの承認が要る）。

### 2.8 堅牢性（b7v13 で実装、実機は未確認、LOG R214）

b7v13 より前の状態（ここに残す）：SD の読み誤りは DMA が `RES_SD`（PIO は `ND_SD`）で完了せずに終わり、BIOS が出し直すだけ。応答中の再初期化はない（起動時の `init_recover` だけ）。どの ab でも止まったら電源を切るまで何も駆動しない（製品では「ゲームが固まる」）。Dreamcast のリセット中の読み（SRST・DEVICE RESET・新しいコマンドで DMA を切って次へ）は実機で何度も通っていて、b7v13 でも変えていない。

#### 止まり方の一覧（区分は `psload::b7rob::ab_class`）

区分：**a** = 止めたまま（バスの競合、g1gate_p 自身の安全の判定、ファームの前提が崩れた）、**b** = 復帰（R14・バス・FPGA を放してから MCU をリセットし、電源投入と同じ道で同じフォルダを出し直す。電源投入ごとに 3 回まで）、**依頼** = ユーザーか診断ビルドが止めた。実機の記録は LOG・runs（§41〜§47、R205〜R213）を検索した結果。

| ab | 名前 | 区分 | 理由 | 実機の記録 |
|---|---|---|---|---|
| 1 | `AB_FAULT` | a | ボールの衝突（g1gate_p が再構成まで切る）。別の駆動元がいる | なし |
| 2 | `AB_MASTER` | a | R14 / グループが落ちた。安全の鍵そのもの | なし |
| 3 | `AB_H16` | a | H16（PCK0）が止まった。g1gate_p の見張りが動かない | なし |
| 4 | `AB_CORE_RUN` | a | g1gate_p がコアを止めた（FPGA 側の判定） | なし |
| 5 | `AB_MODE` | b | 読み返しが一致しない・モード切替の読み返し違い。バスは既知の状態 | 1 回（実行 64、b4v4b。PIO の FIFO 語数の競合、b6v6 で原因を直した） |
| 6 | `AB_GUARD` | a | ガードの外のアクセス（ファームの誤り。リセットしてもまた当たる） | なし（`ogfw` の APPLY と起動前の `capture_boot` でも使うが、それは止まりの道） |
| 7 | `AB_WRITE` | b | コアのレジスタの書き込みが読み返せない | なし |
| 8 | `AB_HANG` | b | 応答のループが 10 s 回らない（SysTick の見張り） | なし |
| 9 | `AB_SRST` | b | RESET_SEEN が消えない | なし |
| 10 | `AB_CORE_RST` | b | （返す場所なし。数えて SECNR を書き直すだけ） | — |
| 11 | `AB_DMACK` | a | データ相の外で DMACKn Low / DMARQ High（Holly 側の線が休んでいない） | なし |
| 12 | `AB_LEVEL` | b | DMA の引き取り中に FIFO の語数が増えた | なし |
| 13 | `AB_TRIP` | a（理由が `AB_HANG` なら b） | SysTick・故障の道が放した。panic・HardFault・PS の期限は a のまま | なし |
| 14〜16 | `AB_PKT`・`AB_OUT`・`AB_PIO` | b | パケット / SET_MODE / PIO の語数が合わない | なし |
| 17 | `AB_QUIESCE` | 依頼 | ボタンの長押し（3 s） | 多数（試験の止め方） |
| 18 | `AB_AUTOQ` | 依頼 | 診断ビルドの自動静止 | 多数 |

**c（診断だけ、止まらない）**：SECNR の消え（`C_NSECNR`、書き直す）、副デバイスへのコマンド（`C_NDEV1`）、データ相の外の DMACK の立ち下がり（`C_NDMACK`）、一致しない FIFO 語数の読み直し（記録の語 29 の `MS_SOFT`）、ホスト側の打ち切り（`RES_HOST`・`START`・`STALL`・`LONG`・`FIFO`、`C_NHOST`）、押し込みの数違い（`RES_PUSH`）、SD の読み誤り（下の再試行のあとも駄目なら `RES_SD` / `ND_SD`、`C_NSDERR`）。起動時の逃げ道（`ESC_*`、何も駆動しない）は今までどおり。

#### SD の読み誤りからの復帰（`card::win_load_rec`、`psload::b7rob::read_with_rec`）

- 速い道は変えていない：最初の窓の読み込みが通ればそのまま（試験用の注入はビルド時の定数で、既定では消える）。
- 失敗して、そのセクタがトラックの中にあるとき（トラックの外の読みは SD の誤りではないので何もしない）：1 ms 空けて読み直し 2 回 → カードの再初期化（HSMCI のリセット、CMD12・CMD7 0、クロック、CMD0、`init` の CMD8・ACMD41・CMD2/3/9/7/16・ACMD6、4 ビット、24 MHz）→ もう 1 回。これでも駄目なら以前と同じ「完了なしで終わる」。
- その間ホストは BSY を見て待つ。BIOS は読みの開始からデータまで約 10 s 待つ（F0 §9.3）。再初期化は生きたカードで数十〜百数十 ms の見込み（ACMD41 の上限で最悪約 2〜3 s、見張りの 10 s の内側）。
- 再初期化で救えなかった読みが 3 回続いたら、読みが 1 回通るまで再初期化はしない（抜けたカードで毎回の読みに時間を足さない）。
- 記録：`PF b4 rec sd fail / reinit / end`（最初の 24 件）、要約ごとの `PF b4 rec`（retry・reinit・reinit_ok・saved・lost）、ブートレコードの `P_SD` 31:16（再初期化 23:16、読み直し 31:24、各 255 で飽和）。

#### 止まりからの復帰（`b4.rs` `rec_try`）

- 区分 b の止まり：いつもの止まりと同じく `fpga_off`（R14 を先に放し、バス・FPGA）→ 記録（`P_END` = `END_REC`、フラッシュの `FW_REC` = 9）→ SD の線を放す → GPBR4 = `rec_mark(n+1, フォルダ)` → `RSTC_CR` = PROCRST | PERRST（常駐部の取り決め X7 と同じ。SYSRESETREQ は使わない）。
- GPBR0 は触らない。常駐部はふつうのリセットとしてアプリを起動する（更新の要求にはならない。GPBR0 に要求の語が残っていたらリセットせず以前の止まり）。
- 次の起動：GPBR4 が形の正しい `rec_mark`（上位 0xC4、n とその補数、フォルダ 1〜9999）で、**RSTC_SR がソフトウェアのリセット**のときだけ復帰の起動（逃げ道にしない）。止まったときのフォルダ（ボタン・`52 82` の切替を含む）を最初に、マウントできなければ電源投入のフォルダ。電源投入（RSTTYP 0）では語が残っていても数えない。
- 上限 `REC_MAX` = 3（電源投入ごと）。4 回目の区分 b、区分 a、依頼の止まりは以前と同じ止まり（B4FL、電源を切るまで何も駆動しない）。
- 見張り（`AB_HANG`）で本体のコードが止まりまで来ないとき（3 s 後に tick がフラッシュの記録を書く道）も、そのあと同じ復帰をする。
- ドライブが消えている時間は起動の時間（常駐部の確認、SD のマウント、`NETGD.BIT` の確認、PS、立ち上げで約 1.3 s の見込み）。その間ホストはドライブなし（0xFF）を見る。BIOS / ゲームがどう戻るかは実機で見る（電源投入で 1.5 s 後に現れる形は Flycast で起動した、`ag16k-ps-f0-bios-trace.md` §10）。

#### スタックの最高水位

- b4 でも起動時にスタックを塗る（`stack.rs`、`stackmark`）。`PF b4 rec stk_used= stk_res= stk_free=`（要約ごと）と、ブートレコードの `P_PHASE` 31:16（使った最大のバイト数）。
- 確保量 8,240 B（b7v12 は 8,280 B。.bss +40 B）。`card::gdi` のフレーム 2,032 → 1,176 B（`walk_dir`・GDI の本文・トラックの検索の 512 B のブロックをカードのスクラッチに）。応答中の一番深い経路（`52 82` / ボタンの切替：run → run_inner → gdi → fat::lookup）が約 850 B 浅くなった。`run` の poll（1,896 B）・`ini_boot`（1,384 B、起動時だけ）・`ogf::on_card`（1,344 B）・`flash_rec`（1,376 B、止まりの道）はそのまま。

#### 大きさ・残り

- 製品のイメージ 99,328 → 102,400 B（上限 114,176 B）。`--features b4`（常駐部なし）もビルドできる。
- 残り：CD-DA の読み誤り（`audio_block`）は今までどおり再生を止めるだけ（再初期化しない）。CMD18 の切り替え（`SD18_OFF`）は誤りのあとも切れたまま（電源断まで CMD17）。panic・HardFault は止まりのまま（区分 a）。DEVICE RESET の再検出・カードの抜き差しは扱っていない。
- 実機での試し方：LOG R214（SD の接点に触る試験はしない。誤りはビルド時の注入で起こす）。

### 2.9 REQ_STAT / GET_SCD の位置（b7v0 で対応）

- **純正**（R130・R172〜R179、`discimg::atapi` のモデル）：GET_SCD 形式 1 は待機中もヘッドの Q（切替のあとの GDI は `00 15 00 0e 41 03 01 00 00 00 00 00 b0 5e`）。プリギャップの中はインデックス 0・残り数、トラックの外は CTRL 4・相対欄 513660。拒否された CD_READ もヘッドを開始 FAD へ動かす。
- **b6v7 まで**：待機中の GET_SCD は E2 の 0 埋め（Q なし）、REQ_STAT のインデックスは常に 1、トラックの外は前のトラック。拒否された読みはヘッドを動かさない。
- **b7v0**：`cdda.rs` `reply_c` が待機中も `scd()`（`discimg::atapi::get_scd_reply` と 1 バイトずつ一致をテスト済み）、REQ_STAT のバイト 2〜4 を `stat_head`（`req_stat_reply` と一致）。`run6h.rs` `rd` の 5/21/00・5/64/00 で `d.head = fad`。
- 残る差：トラックの外で「前の問い合わせのトラック番号を保つ」（`head_position` の `last_tno`）は入れていない（次のトラックを答える）。

### 2.10 その他

- プリギャップの読み（純正は各トラックの前 150 セクタを 0 で返す。R174〜R179）：Mode 1 のトラックなら 2048 B の 0 を返すだけ（S）。音声・Mode 2 のプリギャップは純正が 2,352 / 2,324 B で返すので窓の形を変える（M）。使うゲームは未確認なので後回し。
- `0x52` の他のサブコマンド：openMenu（公開の `gdemu_sdk.c`）が使うものを、openMenu をフォルダ 01 に置いて flycast と実機で確かめる。
- CD-DA の残り（runs §45）：ゲームの CD-DA・繰り返し・EMPH は耳での確認だけ残っている。

## 3. b7v0 で入れたもの

### 3.1 窓を CMD18 で読む

- 純粋な部分：`common/psload/src/b7.rs`。
  - `gather(card, at, dst, scratch)`：ファイルのバイト `at..at+len` を、ブロック境界から始まり行き先が 4 B 境界なら**行き先へ直接**（連続領域の範囲で最大 64 ブロック）、そうでなければ**スクラッチ**（5 ブロック = 2,560 B）に読んでコピー。読みは必ず 1 つの連続領域の中。
  - `sectors_per_gather(ss, user_off, left, want)`：2048 B のトラックは窓に入れる全部のセクタを 1 回で、2352 / 2336 B のトラックは 1 セクタずつ（ユーザーデータが隣のセクタとつながっていない）。
- ファーム：`mcu/netgd/src/b4_card.rs`。
  - `Gc`（`b7::Card`）：1 ブロックなら CMD17（`hsmci::read_block`）、2 ブロック以上なら CMD18（`hsmci::read_blocks_dma_raw`、DMAC チャネル 1。SMC の押し込みはチャネル 0 で、同時には動かない）。
  - `read_sectors`：失敗したら同じセクタを以前の `read_sector`（CMD17、スクラッチの先頭 512 B を使う）で読み直し、`SD_FALLBACK` を数える（初回だけ `PF b4 sdm gather ...` を error で出す）。
  - 窓（`WIN`）とスクラッチ（`SCR`、以前の `BLK` 512 B を置き換え）は 4 B 境界。SRAM1 13,060 → 15,108 B（`.b4keep` の 0x20083F00 まで残り約 1 KB）。
  - `PF b4 sum` のあとに `PF b4 sdm nrd= nsec= fallback=`（gather の読みの回数・セクタ数・CMD17 での読み直し）。`psmodel --b4` はこの行を表示する。
  - `NETGD_B7_SD=17` でビルドすると以前の CMD17 だけの道（比べるため）。既定は CMD18。
  - b7v1（R205）：既定は auto（2352 / 2336 B は窓の空きに数セクタずつ CMD18、遅い・失敗した gather が 1 回あれば電源を切るまで CMD17）。`=18` はガードなし、`=17` は CMD17 だけ。b7-1（MvC2）で 1 セクタ 1 本の CMD18 が約 120 ms/セクタになったため。
  - b7v2（R206）：上の「約 120 ms/セクタ」は読み違い（trace の時間はホストの待ちを含む、Fable）。MvC2 の止まりは打ち切りの NOP への GOOD。`NETGD_B4_NOP=auto` は全ディスクで NOP に ABRT。`hsmci` の DMAC ch1 の待ちに上限。`PF b4 x` に `sd_us`、`PF b4 sdl` に最後の 6 本の CD_READ の SD 時間。
  - SD のクロックは 12 MHz のまま、CD-DA の読み（`audio_block`）は CMD17 のまま。
- 期待：2048 B のトラックは 1 チャンク（4 セクタ）で 16 回の CMD17 → 1〜2 回の CMD18、2352 B は 20 回 → 4 回。SD の時間が大きく減り、残りは押し込みとホストの引き取り（§2.1 の 2.〜4.）。

### 3.2 REQ_STAT / GET_SCD（§2.9）

`common/psload/src/cdda.rs`（`reply_c`、`stat_head`）、`common/psload/src/run6h.rs`（`rd`）。

### 3.3 テスト

- `common/psload/tests/b7.rs`（新規 7 件）：連続ファイルで 4 セクタ = CMD18 1 回、連続領域の境目で 2 回、2352 / 2336 B のセクタは 1 回ずつ、断片化したファイル（1〜130 ブロックの領域 13 個）で全オフセット × 7 通りの長さのバイトがファイルと一致、どの読みも連続領域をまたがない、64 ブロックの上限、エラー（範囲外・読み失敗・スクラッチ不足）、`step` / `sectors_per_gather` の規則、拒否された CD_READ のヘッド。
- `common/psload/tests/cdda.rs` `replies_follow_the_play`：待機中の GET_SCD（形式 0 / 1）と REQ_STAT を 21 か所のヘッドで `discimg::atapi` と照合、切替のあとの純正の生バイト（R130）。
- `cargo test`（psload）296 件、`tools/pinfind` の unittest 210 件（skip 25）すべて通過。

### 3.4 実機での確かめ方（b7v0-d01q、市販データなし）

SD は今のまま（`NETGD.BIT` = v55r、01 GDmenu、02 dcload-ip、11 音声だけの CDI、12 gd_b0hello）。

1. 電源投入 → GDmenu（フォルダ 01、MIL-CD の CDI = 2336 B の Mode 2：1 セクタ 1 回の CMD18 の道）。一覧が出れば IP.BIN と 1ST_READ 292 セクタは新しい道で読めている。
2. 一覧から 12（gd_b0hello、GDI）→ カラーバー。RTT（`PF b4 r`）の 1ST_READ FAD 549201×99 の時間（`tend - tarm`）を b6v7 の約 470 ms と比べる。CRC は GDI と一致（`psmodel --b4` の照合）。
3. `PF b4 sdm`：`fallback=0`、`nrd` が `nsec` よりずっと小さい（2048 B のトラックなら nsec / 4 程度、2352 B なら nsec と同じ）。
4. 02（dcload-ip）→ hello_bba を送る（大きなファイル転送でなく起動の読みの確認）。11（音声だけの CDI）で CD-DA が鳴る（CD-DA の道は変えていない）。
5. （任意）dcload-ip から gdprobe を送り、mksdcard の 03 / 04 に切り替えて GET_SCD・REQ_STAT・スループット（`compare.py` で `stock_20261121_03_img3.txt`・`stock_20261122_08_identify.txt` と）。GET_SCD_1 が `00 15 00 0e 41 03 01 00 00 00 00 00 b0 5e` になれば §3.2 が効いている。
6. 戻し方：b6v7-d01q（または製品の b6v7-d01）を書き戻す（SD はそのまま）。`fallback` が 0 でないときは、`NETGD_B7_SD=17` のビルドで同じ手順をして差を見る。

## 4. 次（B7 の続き）

1. §2.1 の 2.（測る）→ 3.（24 MHz）→ 4.（重ね合わせ）。b7v0 の実機の数字を見てから。
2. §2.2 + §2.3（ボタンと切替の窓）。複数枚組に必要。純粋な状態機械から（discimg の窓のモデルと照合）。
3. §2.4（GDEMU.ini と `reset_goto`）。先にリセットで DC_RSTn が出るかを実機で 1 回見る。
4. §2.5 の断片化（32 → lazy）。**R213 で実装（`ChainMap`）、フォルダ 01〜9999 も。実機未確認**。
5. 市販ゲームの最初の 1 本（ユーザーの手持ち、データはリポジトリに入れない）：起動・ロード時間・FMV・CD-DA・セーブ（VMU は関係なし）。
6. §2.8 の堅牢性。**R214 で実装（b7v13）。実機未確認**（R214 の試験 T1〜T5）。
