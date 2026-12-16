# NetGD

**Dreamcast の GD-ROM ドライブを置き換える基板（GDEMU 系）向けの、オープンソースのファームウェアと FPGA コア。**
[OpenGDEMU](https://github.com/cepawiel/OpenGDEMU)（Colton Pawielski 氏）のフォークです。
NetGD は **GDEMU 6.0（ATSAM3U2E + EP2C5）専用**に作り直したもので、6.0 の基板に合わせた起動・ピン配置・FPGA コアと、読み込みの高速化（SD のまとめ読み、表引きの CRC など）を加えています。開発と実機での確認は 6.0 だけで行っています（上流から引き継いだ v5.5 クローン向けのビルドも残っていますが、保守していません）。
**ホームブリュー（自作ソフト）向け**に開発しています。自作のディスクイメージ、GDmenu、dcload-ip などを Dreamcast で動かすためのものです。

**Open-source firmware and FPGA core for GDEMU-style boards that replace the Dreamcast's GD-ROM drive.**
A fork of [OpenGDEMU](https://github.com/cepawiel/OpenGDEMU) by Colton Pawielski.
NetGD is reworked **for the GDEMU 6.0 (ATSAM3U2E + EP2C5) only**: boot, pin map and FPGA core are adapted to the 6.0 board, and reads are sped up (batched SD reads, table CRC and more). Development and hardware testing are done on the 6.0 only (the v5.5-clone build inherited from upstream is still in the tree but not maintained).
It is developed **for homebrew**: running your own disc images, GDmenu, dcload-ip and similar on a Dreamcast.

> [!WARNING]
> **実験的なソフトウェアです。** GDEMU 6.0（ATSAM3U2E + EP2C5）では、電源投入から GDmenu、GDI / CDI イメージ、CD 音声、dcload-ip、市販ゲームの起動、ボタンでのディスク切替、`GDEMU.ini` まで実機（Dreamcast + GDEMU 6.0）で動いています（2026-12-03）。読み込みの速さは純正とほぼ同じ（大きな読みの平均で約 97 %。測り方は同じではありません）ですが、できないことも多くあります（下の「状況」）。
> **書き込むと純正ファームウェアは消えます。** 純正ファームは吸い出せないので、元に戻す方法はありません。壊れても構わない基板以外には書き込まないでください。
> 純正ファームウェア、ゲームのダンプ、BIOS のバイト列は、このリポジトリにも issue にも載せないでください（配布しません）。ビルド済みの NetGD は下の「ダウンロード」にあります。
>
> **Experimental software.** On the GDEMU 6.0 (ATSAM3U2E + EP2C5) it boots to GDmenu at power-on, serves GDI and CDI images, plays CD audio, runs dcload-ip, boots commercial games, switches discs with the board button and reads `GDEMU.ini`, all verified on a real Dreamcast with a GDEMU 6.0 board (2026-12-03). Reads are about as fast as the stock firmware (about 97 % on the average of large reads, measured under different conditions), but many things are not done (see "Status" below).
> **Flashing erases the stock firmware for good.** It cannot be dumped, so there is no way back. Only flash a board you can afford to lose.
> Never post stock firmware, game dumps or BIOS bytes in this repository or its issues; none of them are distributed here. Prebuilt NetGD files are under "Download" below.

## 状況 / Status

2026-12-05、実機（Dreamcast + GDEMU 6.0）で確認。製品ファームは **常駐部 + b7v14**（feature `b4,resident`、SD と BBA から更新でき、BBA 経由で SD に書き込める形、R218）+ FPGA ビットストリーム **v55r**。常駐部なしの **b7v6**（feature `b4`）も同じように動きます。詳細は B6 までが [`docs/research/ag16k-ps-runs-20261124.md`](docs/research/ag16k-ps-runs-20261124.md) の §41〜§47、B7（b7v1〜b7v14）・BBA の SD 書き込み・管理ツール一式が [`docs/research/LOG.md`](docs/research/LOG.md) の R205〜R220 と [`docs/research/ag16k-b7-plan.md`](docs/research/ag16k-b7-plan.md)（いずれも日本語）。

Verified on real hardware (Dreamcast + GDEMU 6.0) on 2026-12-05. Product firmware **resident + b7v14** (features `b4,resident`, updatable from the SD card and over the BBA, with SD writes over the BBA, R218) with FPGA bitstream **v55r**; **b7v6** (feature `b4`, no resident) works the same otherwise. Details: up to B6 in runs §41–§47 of the first file above; B7 (b7v1–b7v14), SD writes over the BBA and the manager tool suite in LOG entries R205–R220, the B7 plan and the resident plan [`docs/research/ag16k-b7-resident-plan.md`](docs/research/ag16k-b7-resident-plan.md) (all Japanese).

| 項目 / Item | 状態 / State | 備考 / Notes |
|---|---|---|
| 電源投入で GDmenu / Power-on boot to GDmenu | 動く / Works | SD のフォルダ `01` を自動で起動。arm や Start 操作は不要 / Folder `01` on the SD card boots by itself; no arming, no Start press |
| GDmenu の一覧と選択 / GDmenu list and select | 動く / Works | GDEMU の `0x52` コマンド（版 5.20.0 を返す）/ GDEMU `0x52` protocol, reports version 5.20.0 |
| GDI（2048 / 2352 B のトラック）/ GDI images | 動く / Works | |
| CDI（MIL-CD、Mode 2）/ CDI images | 動く / Works | GDmenu 自体が MIL-CD の CDI / GDmenu itself is a MIL-CD CDI |
| CD 音声トラック / CD-DA audio tracks | 動く / Works | BIOS の CD プレーヤー（再生・曲送り・一時停止・停止）と KOS で確認。ゲーム中の曲（切り替え・繰り返し・読み込み中の再生）も Redump の cue/bin のゲーム 1 本で耳で確認（R244）。CDCLK を立ち上げから出す必要があり、6.0 基板の SCK / SDAT のボールは v5.5 の表と逆（v55r で修正） / Checked with the BIOS CD player and KOS. CDCLK must run from bring-up, and the 6.0 board's SCK/SDAT balls differ from the v5.5 pin table (fixed in v55r). In-game music (track changes, looping, playing during loads) was ear-checked with one game from a Redump cue/bin (R244) |
| dcload-ip（BBA）/ dcload-ip over the BBA | 動く / Works | GDmenu から起動、PC からの送信・実行・出力を確認 / Started from GDmenu; upload, run and output verified |
| 市販ゲーム / Commercial games | 動く（2 本で確認）/ Works (two titles tested) | Crazy Taxi と Marvel vs. Capcom 2 が起動して遊べた。利用者自身の Redump のダンプを GDI に変換したもの。当時は cue が未対応で GDI に変換した（R222 で cue/bin をそのまま出せるようにした：実機確認 R226）。MvC2 のオープニングのメニューの後の止まりは b7v2 で直した（BIOS が読みを打ち切った後の ATA NOP にはすべて ABRT を返す）/ Crazy Taxi and Marvel vs. Capcom 2 boot and play. From the tester's own Redump dumps converted to GDI. cue was not supported then (R222 adds direct Redump cue/bin serving; verified on hardware in R226). A MvC2 hang after its opening menu was fixed in b7v2 (every ATA NOP, i.e. the BIOS aborting a read, is answered ABRT) |
| 逃げ道 / Escapes | 動く / Works | 基板のボタンを押したまま電源を入れるとドライブを駆動しない（SWD 用）。`NETGD.BIT` が無い・おかしい場合や前回が異常終了のときも駆動しない。起動の記録は内蔵フラッシュの最後のページ `0x9FF00` で、`tools/pinfind/psmodel.py` で解読 / Hold the board button at power-on to keep the drive off (for SWD). Also off when `NETGD.BIT` is missing or bad, or the last run ended abnormally. The boot record lives in the last flash page `0x9FF00`, decoded by `tools/pinfind/psmodel.py` |
| 読み込み速度 / Read throughput | **純正とほぼ同じ** / **about the same as stock** | v7n（2026-12-05 から既定、R236）で SD の先読みと CRC の省略：大きな読みの平均 約 2,202 KiB/s（純正 約 2,279 KiB/s の約 97 %）、32 セクタの読み 1 回 約 21.5 ms（約 2,970 KiB/s）。それまでの経過：b7v5 で約 3 倍に：チャンクごとのビット演算の CRC が読みの時間の約 2/3 だったので、表引きの CRC をホストの引き取りの間に計算。b7v6 で SD を 12 → 24 MHz（実機確認、読み直し 0 回）。Crazy Taxi の 1ST_READ（717 セクタ）が 2.6 s → 0.70 s、大きな読みの平均 1,630 KiB/s（純正 約 2,279 KiB/s）。下の表を参照。SD の読みは CMD18 のまとめ読み（遅い・失敗したら CMD17 に戻すガードつき、b7v2） / v7n (default since 2026-12-05, R236) reads the SD ahead and skips the diagnostic CRC: large reads average about 2,202 KiB/s (about 97 % of stock's ~2,279 KiB/s) and one 32-sector read takes about 21.5 ms (~2,970 KiB/s). Earlier steps: ~3x faster in b7v5: the per-chunk bit-wise CRC was ~2/3 of read time, so a table CRC now runs while the host drains the FIFO. b7v6 runs the SD at 24 MHz instead of 12 MHz (verified on hardware, no re-reads). Crazy Taxi's 1ST_READ (717 sectors) went from 2.6 s to 0.70 s; large reads average 1,630 KiB/s (stock ≈ 2,279 KiB/s). See the table below. SD reads are batched CMD18 with a guard that falls back to CMD17 (b7v2) |
| ボタン（動作中）/ Board button while running | 動く / Works | 短く押すと次の番号のフォルダのイメージへ（b7v3）。純正と同じ切替の窓（ディスクなし → 準備中 → Unit Attention 6/28/00）を出し、BIOS の CD プレーヤーが新しいディスクを読み直した。3 s の長押しでドライブを止める（以前の動き）/ A short press switches to the next numbered folder's image (b7v3), with a stock-like disc-change window (no medium → becoming ready → Unit Attention 6/28/00); the BIOS CD player re-read the new disc. Holding it 3 s stops the drive (the old behaviour) |
| `GDEMU.ini` | 動く / Works | 起動時に読む（b7v4）：`open_time` / `detect_time`（切替の窓の長さ）、`reset_goto`（電源投入時のフォルダ。読めなければビルド時のフォルダ）。ほかのキーは使わない / Read at boot (b7v4): `open_time` / `detect_time` (the change window) and `reset_goto` (the power-on folder, falling back to the build-time folder if it cannot be loaded). Other keys are not used |
| Dreamcast のリセット / Dreamcast reset | 動く / Works | リセット（DC_RSTn）で `reset_goto` のフォルダに戻る（b7v4）。ゲーム中のソフトリセットで GDmenu に戻った。ただしタイトル画面などでのソフトリセットは DC_RSTn を出さず、本体のメニューに行くだけ。netgd-menu からゲームを起動したときは、引き渡しで出る最初のリセット（`52 82` から 8 s の中）を無視するので、ゲームがそのまま起動する（R242、実機確認 2026-12-08、R245） / A reset (DC_RSTn) switches back to the `reset_goto` folder (b7v4); an in-game soft reset returned to GDmenu. Some soft resets (e.g. on a title screen) do not pull DC_RSTn and just go to the BIOS menu. After a launch from netgd-menu, the first reset of the hand-off (within 8 s of `52 82`) is ignored, so the game boots (R242, verified on hardware 2026-12-08, R245) |
| イメージの形式・フォルダ / Image formats and folders | 一部 / Partial | フォルダ番号は `01`〜`9999`（2〜4 桁）。トラックのファイルが細切れでも読める（使い込んだカードで 1 GB のトラックが 144 か所に分かれた Crazy Taxi を確認）。長いファイル名も可（b7v12、R213）。Redump の GD-ROM の cue/bin は変換なしで置ける（統合版 b8i、R222・R226 実機確認：Crazy Taxi が起動。PC から `netgd send <cue>` でも送れる、R228 実機確認）。MDS/CCD・ISO はカードにそのまま置けない（PC の `netgd send` / `netgd convert` が CDI か GD の cue の組に変換する、R248、実機未確認） / Folder numbers `01`–`9999` (2–4 digits). Fragmented track files are read (Crazy Taxi with its 1 GB track in 144 pieces verified), long file names work (b7v12, R213). Redump GD-ROM cue/bin sets can be copied as they are (integration build b8i, R222/R226 verified on hardware: Crazy Taxi boots; `netgd send <cue>` sends them from the PC, R228 verified). MDS/CCD and ISO cannot be copied as they are (`netgd send` / `netgd convert` convert them on the PC to a CDI or a GD cue set, R248, not yet verified on hardware) |
| `CD_READ` の変種 / `CD_READ` variants | 動く（統合版 b8i）/ Works (integration build b8i) | 17 セクタを超える PIO、MSF 指定、生セクタ・ヘッダ・サブヘッダ・Form 2、プリギャップ、`CD_READ2`、DMA の埋め。試験ディスク `tools/cdvar` で 57/57（R224・R226 実機確認）。b7v14 では拒否 / PIO over 16 sectors, MSF addressing, raw / header / subheader / Form 2, pregap, `CD_READ2`, padded DMA; 57/57 with the test disc `tools/cdvar` (R224/R226, verified on hardware). Refused by b7v14 |
| 複数枚組の入れ替え / Multi-disc swap | 一部 / Partial | ボタンで次の番号のフォルダに入れ替えられる。複数枚組のゲームでは未確認 / The button swaps to the next numbered folder; not yet tried with a multi-disc game |
| ファーム更新 / Firmware update | SD と BBA から動く / Works from SD and over the BBA | 16 KB の常駐部（`0x80000`〜`0x83FFF`）が本体（`0x84000`〜）を書き換える。SD のルートに今と違う `NETGD.OGF` を置いて電源を入れるだけで自動で更新（b7v9〜b7v10、R211）。壊れたファイルは書かずに断り、二度と頼まない。書き込み中の電源断は次の電源投入で自動で書き直す。ボタンを押したまま電源を入れると、本体を通さずに常駐部が `NETGD.OGF` を書く（予備）。BBA からは §7 のツール（dcload-ip で走らせる）で更新できる（b7v11、R212）。常駐部そのものは SWD でしか書き換えられない / A 16 KB resident (`0x80000`–`0x83FFF`) rewrites the application (`0x84000`–). Put a different `NETGD.OGF` in the card root and power on: the update runs by itself (b7v9–b7v10, R211). A broken file is refused, never written, and not asked for again; a power cut while writing is repaired at the next power-on. Holding the button at power-on makes the resident write `NETGD.OGF` without going through the application (fallback). Updates over the BBA use the tool in §7, run from dcload-ip (b7v11, R212). The resident itself can only be rewritten over SWD |
| 堅牢性 / Robustness | 一部 / Partial | b7v13（R214、実機確認）：応答中の SD の読み誤りは読み直しとカードの再初期化で救う（再初期化は約 0.1 s、ゲームは止まらない）。直せる種類の止まりは MCU をリセットして同じフォルダを出し直し、約 1 s の中断のあとゲームが続いた（電源投入ごとに 3 回まで）。短い間に 2 回続くと Dreamcast の側が読み込みをやめる / b7v13 (R214, verified on hardware): SD read errors while serving are retried and the card re-initialised (about 0.1 s, the game keeps going). Recoverable stops reset the MCU and serve the same folder again; after a ~1 s gap the game carried on (at most 3 per power-on). Two such resets in quick succession make the Dreamcast give up |
| BBA 経由の SD への書き込み（G2）/ SD writes over the BBA (G2) | 動く（b7v14、管理ツール一式も）/ Works (b7v14, plus the manager tool suite) | PC のゲームイメージを BBA で SD カードのフォルダに書く（§8）。試験ビルド b8sdw2 + `netgd-recv` で 96 MiB の GDI を 2 分 19 秒（照合込み 705 KiB/s）、PC で元とバイト一致、chkdsk 問題なし（R217）。b7v14 は同じ機能を製品に既定で入れたもの（R218）。b7v14 で普段の遊びと書き込み中の電源断 → 再開を確認（R218） / Writes a PC game image to a folder on the SD card over the BBA (§8). With the test build b8sdw2 and `netgd-recv`, a 96 MiB GDI took 2 min 19 s (705 KiB/s including verify), byte-identical on the PC, chkdsk clean (R217). b7v14 has the same feature on by default in the product (R218); normal play and a power cut during a write followed by resume were checked on b7v14 (R218) |
| DC TOOLBOX と SD / VMU Manager（Dreamcast の画面）/ DC TOOLBOX and SD / VMU Manager (on the Dreamcast) | 主な機能は動く（一部未確認）/ Main features work (some not verified) | 新しい画面、ディスクの絵、日本語／英語、お気に入りなど。2026-12-13〜15 の実機確認の範囲は下の §10 / New screens, disc art, Japanese / English, favourites and more. What was checked on hardware from 2026-12-13 to 12-15 is listed in §10 below |


### 読み込みの速さ / Read speed

2026-12-03、実機（Dreamcast + GDEMU 6.0 + v55r）、Crazy Taxi を GDmenu から起動して RTT で測定（[`docs/research/LOG.md`](docs/research/LOG.md) R209・R210）。
Measured on hardware (Dreamcast + GDEMU 6.0 + v55r) on 2026-12-03, booting Crazy Taxi from GDmenu, timed over RTT (LOG R209, R210).

| 読み / Read | b7v4 | b7v5（表引き CRC / table CRC、SD 12 MHz） | **b7v6（SD 24 MHz）** | 純正 / Stock 5.20 |
|---|---|---|---|---|
| 1ST_READ 717 セクタ / sectors（約 1.4 MB） | 2,606 ms（550 KiB/s） | 855 ms（1,678 KiB/s） | **696 ms（2,061 KiB/s）** | — |
| 32 セクタの読み 1 回 / one 32-sector read | 115〜118 ms | 38〜39 ms | **31 ms（2,060 KiB/s）** | — |
| 大きな読みの平均 / average of large reads | 約 / ~560 KiB/s | 1,451 KiB/s | **1,630 KiB/s** | 約 / ~2,279 KiB/s |

**v7n（2026-12-05 から既定、R236）**：SD の次の窓をホストの引き取りの間に先読みし、診断用の CRC-32 を省いた読み（R223・R226）。同じ Crazy Taxi の 1ST_READ が **464 ms（3,089 KiB/s）**、大きな読みの平均 **約 2,202 KiB/s**（DIAG ビルドで測定）。製品の設定の b8i-v7n で Crazy Taxi・MvC2・CD-DA・細切れのフォルダ・cue/bin・リセットとボタンを実機で確認（R235）。SD の CRC16 は今までどおりハードウェアが毎回確かめます。前の読み方は `NETGD_B8_RD=v6` で戻せます（判断メモ [`docs/research/read-mode-default.md`](docs/research/read-mode-default.md)）。
**v7n (default since 2026-12-05, R236):** the next SD window is read ahead while the host drains the current one, without the diagnostic CRC-32 (R223, R226). The same Crazy Taxi 1ST_READ takes **464 ms (3,089 KiB/s)**, large reads average **~2,202 KiB/s** (DIAG build). The product-config build b8i-v7n was checked on hardware with Crazy Taxi, MvC2, a CD-DA disc, fragmented folders, cue/bin, resets and the button (R235). The SD CRC16 is still checked by the hardware on every block. `NETGD_B8_RD=v6` restores the previous path.

純正の値は 16 セクタの PIO 読み 64 回の測定（LOG R119・R124）で、条件は同じではありません。v7n の 1 チャンク（8,160 B）約 2.41 ms のうち、SD の読みが約 7 割（1.70 ms）、FPGA への押し込みが約 3 割（0.62 ms）です。この Crazy Taxi のイメージのデータのトラックは 2352 B のセクタ（Redump の形）で、その場合は SD の読み命令（CMD18）が 1 チャンクにほぼ 2 本出ています（2048 B のトラックでは 1 本）。1 本ごとに約 0.4 ms の固定の待ちがあるので、2352 B のトラックを 1 本で読むのが次の改善の候補です（2026-12-09 の記録とコードの分析）。
The stock figure comes from 64 PIO reads of 16 sectors (LOG R119, R124), so the conditions differ. Of v7n's ~2.41 ms per chunk (8,160 B), the SD read takes about 70 % (1.70 ms) and the push into the FPGA about 30 % (0.62 ms). This Crazy Taxi image has a 2352-B-sector data track (Redump layout); for such tracks the SD read command (CMD18) is issued almost twice per chunk (once on 2048-B tracks), each with a fixed wait of about 0.4 ms, so reading a 2352-B chunk with one command is the next candidate for speed-ups (analysis of the logs and the code, 2026-12-09).

残り（イメージの形式、`CD_READ` の変種、堅牢性、読み込み速度のさらなる改善）の計画と優先順位は [`docs/research/ag16k-b7-plan.md`](docs/research/ag16k-b7-plan.md)（B7）にあります。

The plan and priorities for what remains (image formats, `CD_READ` variants, robustness, and read speed still below stock) are in [`docs/research/ag16k-b7-plan.md`](docs/research/ag16k-b7-plan.md) (B7, Japanese).

## 使い方の説明書 / User guides

初めての方向けのやさしい説明書です（日本語と英語を併記）。 / Friendly guides for newcomers (Japanese and English side by side).

English-only versions: [Installation](docs/guide/install.en.md) ・ [Using it with the Dreamcast](docs/guide/usage.en.md) ・ [PC software](docs/guide/pc-software.en.md)

- [導入方法 / Installation](docs/guide/install.md) — 必要なもの、ERASE の注意、ビルド、SWD での書き込み、SD カード、更新 / what you need, the ERASE warning, building, SWD flashing, the SD card, updates
- [使い方 / Using it with the Dreamcast](docs/guide/usage.md) — SD の置き方、イメージの形式、GDmenu、ボタン、`GDEMU.ini`、既知の制限 / SD layout, image formats, GDmenu, the button, `GDEMU.ini`, known limits
- [パソコンソフトの使い方 / PC software](docs/guide/pc-software.md) — `netgd` のコマンド・GUI・MCP、VMU、トラブルシューティング / the `netgd` command, GUI and MCP, VMUs, troubleshooting

画面写真つきの操作ガイド（Dreamcast の画面と PC ソフト、日本語と英語）：**https://iwa-kasoutuuuuuka.github.io/NetGD/manual/**（ソースは [docs/manual/index.html](docs/manual/index.html)）。

The operation manual with screen pictures (Dreamcast screens and PC software, in Japanese and English): **https://iwa-kasoutuuuuuka.github.io/NetGD/manual/** (source: [docs/manual/index.html](docs/manual/index.html)).

## ダウンロード / Download

ビルド済みのファイル（[Releases](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest)）。 / Prebuilt files ([Releases](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest)).

| ファイル / File | 中身 / Contents |
|---|---|
| [**netgd-sd.zip**](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest/download/netgd-sd.zip) | SD カードの中身一式：`NETGD.BIT`、`GDEMU.ini`、DC TOOLBOX（フォルダ `02`）。展開して FAT32 のカードのルートに置き、ゲームを `03` 以降に足します。 / The SD card contents: `NETGD.BIT`, `GDEMU.ini` and DC TOOLBOX (folder `02`). Extract to the root of a FAT32 card and add games as `03` onwards. |
| [**netgd-firmware.zip**](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest/download/netgd-firmware.zip) | マイコンに SWD で書くファーム（`resident.elf`・`app.elf`）、更新用の `NETGD.OGF`、組になる `NETGD.BIT`。 / The firmware to flash over SWD (`resident.elf`, `app.elf`), `NETGD.OGF` for later updates and the matching `NETGD.BIT`. |
| [**DC-Toolbox.cdi**](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest/download/DC-Toolbox.cdi) | DC TOOLBOX のディスクだけ（すでに NetGD を使っている人向け）。 / The DC TOOLBOX disc alone (if you already run NetGD). |
| [**netgd-pc-windows.zip**](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest/download/netgd-pc-windows.zip) | PC 用ソフト（`netgd-gui.exe`・`netgd.exe`、Windows）。任意。 / The PC software (`netgd-gui.exe`, `netgd.exe`; Windows). Optional. |
| [SHA256SUMS.txt](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest/download/SHA256SUMS.txt) | 照合用 / checksums |

> [!WARNING]
> **ファームを書くと、基板の純正ファームウェアは永久に消えます。** 対象は GDEMU 6.0（ATSAM3U2E + AG16K）だけです。書き込む前に[導入方法](docs/guide/install.md)を最後まで読んでください。
>
> **Flashing erases the board's stock firmware for good.** GDEMU 6.0 (ATSAM3U2E + AG16K) only. Read the whole [installation guide](docs/guide/install.md) before flashing.

## クイックスタート / Quick start

詳しい手順は上の[導入方法](docs/guide/install.md)にあります。以下は要点です。 / The full procedure is in the [installation guide](docs/guide/install.md) above; this is the short version.

**必要なもの / You need:** GDEMU 6.0 基板（ATSAM3U2E + EP2C5）、SWD プローブ（Raspberry Pi Pico に `debugprobe` を入れたもの）、Rust、Quartus II 13.0 SP1、FAT32 の SD カード。 / A GDEMU 6.0 board (ATSAM3U2E + EP2C5), an SWD probe (a Raspberry Pi Pico running `debugprobe`), Rust, Quartus II 13.0 SP1, and a FAT32 SD card.

### 1. FPGA ビットストリーム v55r / The FPGA bitstream (v55r)

ビットストリームはリポジトリに入っていません。ビルド済みの `NETGD.BIT` は[ダウンロード](#ダウンロード--download)の zip に入っています。自分で作る場合は [`fpga/v55r-ep2c5/`](fpga/v55r-ep2c5/README.md) のソースから Quartus II 13.0 SP1 で作り（手順は同じ README の §4）、出力 `NETGD.BIT`（= `.rbf`）を SD カードのルートに置きます。

The bitstream is not in the repository. A prebuilt `NETGD.BIT` is in the [download](#ダウンロード--download) zips; to build your own, use [`fpga/v55r-ep2c5/`](fpga/v55r-ep2c5/README.md) with Quartus II 13.0 SP1 (see §4 of that README; the file is Japanese) and put the resulting `NETGD.BIT` (the `.rbf`) in the SD card root.

### 2. ファーム b7v6 / The firmware (b7v6)

```sh
cd mcu/netgd
# NETGD_B4_DIR = 起動する SD のフォルダ番号（1〜99、省略すると 01） / the SD folder to boot (1-99, default 01)
NETGD_B4_DIR=01 DEFMT_RTT_BUFFER_SIZE=4096 \
  cargo build --release --no-default-features --features b4
```

ほかのビルド時の環境変数（`NETGD_B4_NOP=auto|good|abrt` など）は [`mcu/netgd/Cargo.toml`](mcu/netgd/Cargo.toml) の `b4` の説明と [`docs/research/ag16k-b4-plan.md`](docs/research/ag16k-b4-plan.md) に、B7 のもの（`NETGD_B7_BTN`・`NETGD_B7_RESET_GOTO`・`NETGD_B7_RD`・`NETGD_B7_SD_HZ` など）は [`docs/research/LOG.md`](docs/research/LOG.md) の R205〜R210 にあります。`--target-dir` は変えないでください（下の注意を参照）。

Other build-time variables (e.g. `NETGD_B4_NOP=auto|good|abrt`) are described at the `b4` feature in [`mcu/netgd/Cargo.toml`](mcu/netgd/Cargo.toml) and in [`docs/research/ag16k-b4-plan.md`](docs/research/ag16k-b4-plan.md); the B7 ones (`NETGD_B7_BTN`, `NETGD_B7_RESET_GOTO`, `NETGD_B7_RD`, `NETGD_B7_SD_HZ`, ...) in LOG entries R205–R210. Do not change `--target-dir` (see the note below).

### 3. ファームとビットストリームの組み合わせ / Matching firmware and bitstream

ファームはビットストリームの長さ・チェックサム・CRC-32 を確かめ、合わないと何も駆動せずに止まります。必ず組み合わせて使ってください。

The firmware checks the image's length, checksum and CRC-32 and drives nothing if they do not match, so the two must be paired:

| ファーム / Firmware | ビットストリーム / Bitstream |
|---|---|
| b6v7 以降 / b6v7 and later | v55r |
| b6v5 / b6v6 | v55q |

### 4. SD カード / The SD card

```
(SD のルート / card root)
  NETGD.BIT      FPGA ビットストリーム（v55r）/ the FPGA bitstream
  GDEMU.ini      （任意）open_time / detect_time / reset_goto  (optional)
  01/            GDmenu など、電源投入で起動するイメージ / the image booted at power-on, e.g. GDmenu
  02/ 03/ ...    ゲーム。フォルダごとに .GDI（無ければ .CDI）を 1 つ / games: one .GDI (else .CDI) per folder
```

フォルダ番号は `01`〜`9999`（2〜4 桁、先頭の 0 は任意）です。GDmenu の一覧からフォルダを選びます（基板のボタンの短い押しでも次のフォルダへ）。Redump の GD-ROM の cue/bin は、GDI に変換せずに、`.cue` と `.bin` をそのまま 1 つのフォルダに置けます（MDS/CCD・ISO はそのままでは置けません。PC の `netgd send` / `netgd convert` で変換します）。GDmenu・IP.BIN・ゲームのデータは各自で用意します（このリポジトリには含まれません）。

Folder names are numbers `01`–`9999` (2–4 digits, leading zeros optional); GDmenu lists them and boots the one you pick (a short press of the board button also steps to the next folder). Redump GD-ROM cue/bin sets can be copied as they are (the `.cue` and its `.bin` files in one folder, no GDI conversion); MDS/CCD and ISO cannot be copied as they are (`netgd send` / `netgd convert` convert them on the PC). You supply GDmenu, IP.BIN and the game data yourself; none of it is in this repository.

### 5. 書き込み（SWD）/ Flashing over SWD

Pico の `debugprobe`（≥ 2.2.0）を SWD でつなぎます（配線と ERASE の注意は [`INSTALL.md`](INSTALL.md) と [`docs/research/gdemu60-bringup.md`](docs/research/gdemu60-bringup.md)）。純正ファームが残る基板は先に ERASE が必要で、**この操作で純正は永久に消えます**。

```sh
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --binary-format elf \
  target/thumbv7m-none-eabi/release/netgd
probe-rs reset    --chip ATSAM3U2E --protocol swd --speed 100
```

- `--chip ATSAM3U2E --protocol swd --speed 100` を毎回付けます（プローブは 100 kHz で使う）。 / Pass `--chip ATSAM3U2E --protocol swd --speed 100` every time (the probe runs at 100 kHz).
- ファームが動いている間は Pico の USB が固まることがあります。**基板のボタンを押したまま電源を入れる**と、ドライブを駆動しない状態で SWD が使えます。 / While the firmware runs the Pico's USB can hang. **Power the board on with the button held** to keep the drive off and use SWD.
- 書き込むとファームは `0x80000` から始まり、純正に戻す手段はありません。 / The firmware is flashed at `0x80000`; there is no way back to the stock firmware.
- 電源を入れる（Dreamcast から給電）と、SD の読み込み → `NETGD.BIT` のロード → GDmenu の順に動きます。 / Power the Dreamcast on: the board reads the SD card, loads `NETGD.BIT`, and GDmenu boots.

## 目標 / Goals

| # | 目標 | Goal | 状況 / Status |
|---|------|------|---------------|
| **G1** | **GDEMU 6.0 基板で動く**（上流は v5.5 / v5.15b クローンのみ） | **Run on GDEMU 6.0 boards** (upstream targets v5.5 / v5.15b clones only) | **達成（実機確認 2026-12-02）**：MCU は ATSAM3U2E、FPGA は **AGM AG16KDDF256**（ビットストリーム v55r は EP2C5 用で、SD から `NETGD.BIT` として読む）。電源投入から GDmenu、GDI / CDI、CD 音声、市販ゲームまで動く / **Achieved (verified on hardware, 2026-12-02):** ATSAM3U2E MCU; the bitstream v55r is loaded from the SD card as `NETGD.BIT`. Boots to GDmenu at power-on and serves GDI / CDI, CD audio and commercial games |
| **G2** | **ブロードバンドアダプタ（BBA）経由で SD カードにゲームイメージを書き込む**（本家 GDEMU では不可） | **Write game images to the SD card over the Broadband Adapter** (the original GDEMU cannot) | ファーム側（F1〜F8）、PC 側の netgd-send、Dreamcast 側の netgd-recv・netgd-t2・netgd-menu を実装済み。**達成（実機確認 b7v14 以降、LOG.md R215〜R219・R231・R238・R244・R245）**：NetGD 6.0 で BBA 経由の SD 書き込みが動く。512 MiB の PUT が 815 KiB/s（R238）、Redump の cue/bin 1.1 GiB を `netgd send` で送って起動・再生まで確認（R244）、GUI の番号振り直し・削除も実機で確認（R245。GUI のファーム更新は「同じファームなので何も書かない」場合まで） / **Achieved (verified on hardware from b7v14 on; LOG.md R215–R219, R231, R238, R244, R245):** SD writes over the BBA work on NetGD 6.0. A 512 MiB PUT ran at 815 KiB/s (R238), a 1.1 GiB Redump cue/bin sent with `netgd send` booted and played (R244), and GUI renumber and delete were confirmed on hardware (R245; the GUI firmware update only as far as "already running, nothing written") |
| **G3** | **本家 GDEMU と同等の機能を持ち、より高性能** | **Match the original GDEMU's features, with better performance** | 一部（2026-12-03）：GDmenu 用の `0x52`、番号フォルダ、ボタンでの次のディスク（純正と同じ切替の窓）、`GDEMU.ini`（`open_time`・`detect_time`・`reset_goto`）、リセットで `reset_goto` に戻ることは実機で動く。読み込み速度は b7v5・b7v6 で約 3.7 倍、v7n（既定）で純正とほぼ同じ（大きな読みの平均で約 97 %）。残りはイメージの形式、`CD_READ` の変種、常駐部（ブートローダー）、堅牢性、速度。計画は B7 / Partly (2026-12-03): `0x52` for GDmenu, numbered folders, next-disc on the button (with a stock-like change window), `GDEMU.ini` (`open_time`, `detect_time`, `reset_goto`) and returning to `reset_goto` on reset work on hardware. Reads got ~3.7x faster in b7v5/b7v6 and, with v7n (the default), are about as fast as stock (~97 % on the average of large reads). Remaining: image formats, `CD_READ` variants, the resident updater / bootloader, robustness, and speed. Plan: B7 |

詳細な計画（フェーズ、モデルの役割分担、未解決の課題）は [`docs/PLAN.md`](docs/PLAN.md) にあります。

The full plan (phases, roles, open issues) is in [`docs/PLAN.md`](docs/PLAN.md) (Japanese).

## 実機での履歴 / Hardware history

純正 GDEMU 6.0 での試験と立ち上げの経過です（2026-11-23 時点）。現在の状態は上の「状況」を見てください。詳しくは [`docs/research/gdemu60-status-20261123.md`](docs/research/gdemu60-status-20261123.md)（日本語）にあります。

History of the stock-GDEMU tests and the bring-up (as of 2026-11-23); the current state is in "Status" above. Details are in [`docs/research/gdemu60-status-20261123.md`](docs/research/gdemu60-status-20261123.md) (Japanese).

### GDEMU 6.0 の立ち上げ / GDEMU 6.0 bring-up

| 段階 / Step | 結果 / Result |
|---|---|
| ERASE / ERASE | 実施済み。この基板の純正ファームは消え、元に戻せません / Done. This board's stock firmware is gone for good |
| SWD / SWD | ERASE の後は 100 kHz で接続でき、書き込みも可能 / Connects at 100 kHz after ERASE, and the flash can be written |
| 診断ファーム census / Diagnostic firmware (census) | 動作。ボタンと SD の検出の線の変化を確認 / Runs. Changes on the button and SD-detect lines were observed |
| 線の試験 / Line probe | 当時の結果。コンフィグ線はその後実機で通った / Result at the time; the configuration lines have since been proven on hardware |
| FPGA のコンフィグ / FPGA configuration | 済（B1 以降、SD の `NETGD.BIT` から。のち v55r）/ Done (B1 onward, from `NETGD.BIT` on the SD card; now v55r) |
| NetGD 本体の起動 / Booting the main NetGD firmware | 済（B4 = 製品の形のファーム、`b4` 機能）/ Done (B4, the product-style `b4` build) |

### ERASE の前に純正 GDEMU 6.0 で試した Dreamcast 側のツール / Dreamcast tools tested on the stock GDEMU 6.0 before ERASE

| 試験 / Test | 結果 / Result |
|---|---|
| KOS の TCP、16 KiB フレーム / KOS TCP, 16 KiB frames | 検査なし 2,139 KB/s、検査あり 1,570 KB/s / 2,139 KB/s without checksums, 1,570 KB/s with |
| 独自の UDP 転送 g2x、32 MiB / Custom UDP transfer g2x, 32 MiB | 全 6 パスが壊れずに終了。最高 2,602 KB/s（CRC なし）、2,306 KB/s（データグラムの CRC）、1,848 KB/s（ファイル全体の CRC も照合） / All 6 passes ended without corrupt data. Best 2,602 KB/s (no CRC), 2,306 KB/s (datagram CRCs), 1,848 KB/s (whole-file CRC too) |
| 直した KOS TCP（`tools/kos-patches`） / Patched KOS TCP | 全 6 パスを 2 回完走、CRC 一致。64 KiB × 2 で最高 2,306 KB/s（CRC なし）、1,652 KB/s（CRC あり）。停止の原因だった `poll()` のデッドロックは計測ツール側で回避 / All 6 passes completed twice with matching CRCs. Best 2,306 KB/s (no CRC) and 1,652 KB/s (CRC) at 64 KiB x 2. The `poll()` deadlock behind the earlier stop is avoided in the benchmark |
| netgd-t2（ドライブを使わない版） / netgd-t2 (no-drive build) | 接続、ファーム更新の拒否、終了、dcload への復帰を確認。SD への書き込みは未確認 / Connection, firmware-update rejection, finish and return to dcload confirmed. SD writes not tested |
| netgd-menu | 起動し、NetGD がないことを正しく表示 / Boots and correctly reports that NetGD is absent |
| gdprobe seq 25c | 長さちょうどの G1 DMA 20 件がすべて完了 / All 20 exact-length G1 DMA reads completed |

純正ファームは消えていますが、NetGD は起動するようになりました。BBA は dcload-ip 経由で実機で動いています。NetGD 本体での SD への BBA 書き込みは、その後に実機で確認済みです（上の状況表の「BBA 経由の SD への書き込み（G2）」を参照）。

The stock firmware is gone, but NetGD now boots, and the BBA works on hardware through dcload-ip. The BBA-to-SD write path with NetGD has since been verified on hardware (see the "SD writes over the BBA (G2)" row of the status table above).

## 構成 / Layout

```
mcu/netgd/      MCU ファームウェア（Rust + embassy、SAM3U4E / SAM3U2E）  MCU firmware (Rust + embassy)
mcu/embassy-atsam3/ SAM3U 用 HAL                                             HAL for the SAM3U
mcu/fwupdater/      RAM で動くファーム更新プログラム（ファームに埋め込み）  RAM-resident updater, embedded in the firmware
common/discimg/     GDI / CDI 解析と ATAPI 応答（no_std、ホストでテスト可能） GDI/CDI parsing and ATAPI replies (host-tested)
common/lzma/        FPGA ビットストリーム用の LZMA 展開                       LZMA decoder for the FPGA bitstream
common/gamecfg/     GAME.CFG などの設定ファイルの解析                         Config file parsing
fpga/amaranth/      FPGA コア（Amaranth HDL）とシミュレーション。`main.py --target ag16k` で AG16K（6.0）用の Verilog を出す   FPGA core (Amaranth HDL) and simulations; `main.py --target ag16k` emits Verilog for the AG16K (6.0)
fpga/v55r-ep2c5/    GDEMU 6.0 用の FPGA 最上位（ビットストリーム v55r のソース。Quartus II 13.0 SP1）  FPGA top level for the 6.0 (source of bitstream v55r)
common/psload/      製品ファーム（`b4`）の SD 読み・ビットストリームのロード・ATAPI 応答の純粋な部分（ホストでテスト可能）  Pure logic of the product firmware (SD read, bitstream load, ATAPI replies; host-tested)
tools/pinfind/      実機の記録の解読（`psmodel.py`）など  Decodes hardware boot records (`psmodel.py`) and more
fpga/Quartus/       Cyclone II 用 Quartus プロジェクト（v5.5 クローン向け）   Quartus project for Cyclone II (v5.5 clones)
tools/gdprobe/      純正 GDEMU を調べる読み取り専用プローブ（KallistiOS）     Read-only GD-ROM probe for the stock GDEMU (KallistiOS)
tools/mksdcard/       調査用 SD カードの中身一式を生成する（Python 標準ライブラリ）     Generates the whole test SD card for the probe (Python stdlib)
tools/fwbackup/       純正 GDEMU 6.0 の MCU フラッシュを読み取り専用で確認・バックアップ（SWD）。吸い出したファイルは非公開     Read-only check and backup of the stock GDEMU 6.0 MCU flash over SWD; dumps stay private
tools/netgd-send/     BBA 経由の SD 書き込みの PC 側（Python）     PC side of writes to the SD card over the BBA (Python)
tools/netgd-recv/     BBA 経由の SD 書き込みの Dreamcast 側（KallistiOS）     Dreamcast side of the BBA writes (KallistiOS)
tools/netgd-t2/       NGTP で受けて SD に書く単体の受け手（KallistiOS）     Standalone NGTP receiver that writes to the SD card (KallistiOS)
tools/netgd-menu/     NetGD 専用メニュー・DC TOOLBOX ディスク（KallistiOS）     NetGD's own menu and the DC TOOLBOX disc (KallistiOS)
tools/netgd-mgr/      SD / VMU Manager（Dreamcast 側のサーバ、KallistiOS）     SD / VMU Manager, the Dreamcast-side server (KallistiOS)
tools/netgd/          SD と VMU を PC から管理（コマンド・GUI・MCP、Python）     SD card and VMU management from the PC (CLI, GUI, MCP; Python)
tools/netgd-ui/       上の 2 つの画面の描画とフォント                             Screen renderer and font shared by the menu and the Manager
tools/netgd-fwupd/    BBA 経由のファーム更新（KallistiOS）     Firmware update over the BBA (KallistiOS)
tools/netgd-ogfput/   BBA から NETGD.OGF を書き換える（§7）     Rewrites NETGD.OGF over the BBA (§7)
tools/fwimage/        ファーム更新イメージ（OGFW）の作成と検査     Builds and checks firmware update images (OGFW)
tools/g2bench/        BBA 転送と SH-4 の速度の計測、UDP 転送 g2x     BBA transfer and SH-4 speed benchmarks, and the g2x UDP transfer
tools/kos-patches/    KOS の TCP 受信の修正（DreamSDK は書き換えない）     KOS TCP receive fix (DreamSDK is left untouched)
tools/netgd-expect/   NetGD の応答を実機なしで予測し、純正の記録と比べる     Predicts NetGD's replies without hardware, to compare with stock records
tools/fwsize/         2E のフラッシュ容量のチェック     Flash size gate for the 2E
tools/ci-local/       CI と同じ確認をローカルで実行     Runs the CI checks locally
tools/ci/             KOS ビルドのスクリプト（GitHub Actions から呼ぶ）     KallistiOS build script (called by GitHub Actions)
docs/               計画・調査・設計・基板の資料                               Plan, research, designs, board notes
```

ファームのクレート名・バイナリ名は `netgd`（`mcu/netgd`、`netgd.elf`）。上流の名前が残るのは IDENTIFY の型番文字列、SD 上の `OPENGDEMU.CFG`、FPGA のファイル名（`OpenGDEMU.rbf` など）だけです。

The firmware crate and binary are `netgd` (`mcu/netgd`, `netgd.elf`). The upstream name remains only in the IDENTIFY model string, the SD-card `OPENGDEMU.CFG` name, and FPGA file names (e.g. `OpenGDEMU.rbf`).

### 6. 常駐部と SD からの更新 / The resident and updates from SD

常駐部を入れると、2 回目からは SWD なしで SD からファームを更新できます。最初の 1 回だけ SWD で常駐部と本体を書きます（手順と確認は [`docs/research/ag16k-b7-resident-plan.md`](docs/research/ag16k-b7-resident-plan.md) §9）。

With the resident installed, later firmware updates need no SWD: they come from the SD card. Only the first install is over SWD (procedure and checks in §9 of the resident plan, Japanese).

```sh
# 常駐部 / the resident (0x80000-0x83FFF)
cd mcu/resident && cargo build --release && cd ../..
python tools/fwimage/fwimage.py --layout 16k seal-resident   mcu/resident/target/thumbv7m-none-eabi/release/resident -o resident.bin --elf-out resident.elf

# 本体（常駐部の後ろ、0x84000〜）/ the application (behind the resident, from 0x84000)
cd mcu/netgd
NETGD_B4_DIR=01 DEFMT_RTT_BUFFER_SIZE=4096   cargo build --release --no-default-features --features b4,resident
cd ../..
python tools/fwimage/fwimage.py --layout 16k seal mcu/netgd/target/thumbv7m-none-eabi/release/netgd -o app.elf
python tools/fwimage/fwimage.py --layout 16k build --elf app.elf --target 2e --format 3 -o NETGD.OGF

# 最初の 1 回だけ SWD で（SD は抜いておく）/ first install only, over SWD (card removed)
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --verify --binary-format elf resident.elf
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --verify --binary-format elf app.elf
```

- **更新：** `NETGD.OGF` を SD のルートに置き、電源を入れます。本体が今と違うファイルに気づくと、常駐部に頼んでリセットし、常駐部が書き込んでから起動します（数秒）。同じファイルなら何もしません。 / **Updating:** put `NETGD.OGF` in the card root and power on. If it differs from what is installed, the application asks the resident (via a reset); the resident writes it and boots it (a few seconds). The same file is left alone.
- **結果：** 常駐部はその起動の結果を GPBR1（`0x400E1294`）に `0x4EB1xxxx` で残します（`probe-rs read ... b32 0x400E1290 8`）。例：`0x4EB10000` = 何もしない、`0x4EB10601` = 頼まれて書いた、`0x4EB10208` = ファイルの CRC が合わず断った。 / **Result:** the resident leaves `0x4EB1xxxx` in GPBR1 (`0x400E1294`): e.g. `0x4EB10000` nothing to do, `0x4EB10601` written on request, `0x4EB10208` refused (file CRC mismatch).
- **予備：** 本体が起動しなくなっても、SD に正しい `NETGD.OGF` を置いて電源を入れれば常駐部が書き直します。ボタンを押したまま電源を入れても同じです。 / **Fallback:** if the application no longer starts, a good `NETGD.OGF` on the card is written at the next power-on; holding the button at power-on does the same.
- 常駐部は開発中はロックしていません（SWD で直せるように）。ロックすると SWD 以外では二度と書き換えられません。 / The resident is not locked during development (so SWD can still fix it).
- 戻すときは、常駐部なしの `b4` ビルド（§2）を SWD で書きます。 / To go back, flash the plain `b4` build (§2) over SWD.

### 7. BBA からの更新 / Updating over the BBA

SD カードを抜かずに、PC から Broadband Adapter 経由でファームを更新できます（§6 の常駐部が入っていること）。Dreamcast で dcload-ip を走らせ、[`tools/netgd-ogfput`](tools/netgd-ogfput/README_ja.md) を PC から送ります。

With the resident from §6 installed, the firmware can be updated from a PC over the Broadband Adapter without taking the card out: run dcload-ip on the Dreamcast and send [`tools/netgd-ogfput`](tools/netgd-ogfput/README_ja.md) from the PC.

```sh
# 更新ファイルは「詰めた」形（114,688 B 固定）で作る / build the update as a FILLED image (always 114,688 bytes)
python tools/fwimage/fwimage.py --layout 16k build --elf app.elf --target 2e --format 3 --fill -o NETGD.OGF
# ツール（DreamSDK）。PC の NETGD.OGF を /pc/ から読む / the tool (DreamSDK); it reads NETGD.OGF from the PC through /pc/
cd tools/netgd-ogfput && make OGF_PATH=/pc/path/to/NETGD.OGF
dc-tool-ip -t <Dreamcast IP> -x netgd-ogfput.elf
```

- **最初の 1 回：** 詰めた `NETGD.OGF` を PC で SD のルートに置き、電源を入れて入れておきます（§6 と同じ）。以後はこのファイルの中身を BBA で上書きします。 / **Once:** put a filled `NETGD.OGF` in the card root from a PC and power on (as in §6). From then on its contents are overwritten over the BBA.
- **書き方：** ドライブはカードの `NETGD.OGF` が占める場所の中だけに書き、FAT・ディレクトリ・MBR には書きません。先頭を無効にしてから中身を書き、ドライブがカードから読み直して照合したあと、先頭を最後に書きます。途中で電源が切れても今のファームのまま起動し、もう一度走らせれば最後まで進みます。 / **How it writes:** the drive only writes inside the sectors the card's `NETGD.OGF` occupies, never the FAT, a directory or the MBR. It invalidates the header, writes the contents, re-reads them from the card to verify, and writes the header last. A power cut leaves the current firmware running; running the tool again finishes the job.
- **適用：** 画面で A か START を長押しすると、その場で常駐部が書き込みます（約 3 秒）。B なら次の電源投入で入ります。更新を頼めるのは電源投入ごとに 1 回なので、更新した直後の起動では電源を入れ直してください。 / **Applying:** hold A or START on the confirmation screen to install now (about 3 s); B installs at the next power-on. One request per power-on, so power-cycle first if this boot just installed an update.
- ツールは NetGD 以外のドライブ（純正 GDEMU など）には何も送りません。 / The tool sends nothing to a drive that is not NetGD (e.g. a stock GDEMU).

### 8. BBA で SD カードにゲームを書く / Writing games to the SD card over the BBA

b7v14 以降（§6 の常駐部 + `NETGD-b7v14.OGF`）。カードを抜かずに、PC のゲームイメージ（`.gdi` / `.cdi`）を Dreamcast の BBA 経由で SD カードの番号つきフォルダに書きます。PC 側は [`tools/netgd-send`](tools/netgd-send)、Dreamcast 側は [`tools/netgd-recv`](tools/netgd-recv/README_ja.md)（dcload-ip で走らせる）。**§7 の「最初の 1 回の詰めた `NETGD.OGF`」はこの機能には要りません**（それはファーム更新のためのもの）。

From b7v14 (the §6 resident + `NETGD-b7v14.OGF`): write a game image (`.gdi` / `.cdi`) from the PC to a numbered folder on the SD card over the Dreamcast's BBA, without taking the card out. PC side: [`tools/netgd-send`](tools/netgd-send); Dreamcast side: [`tools/netgd-recv`](tools/netgd-recv/README_ja.md), run from dcload-ip. **The one-time filled `NETGD.OGF` of §7 is not needed for this** (that is for firmware updates).

```powershell
# 1. PC：ジョブを作る（Windows の Python で。msys の python はドライブ付きのパスを扱えない）
#    PC: make the job (Windows Python; the msys python cannot handle drive-letter paths)
py -3 tools\netgd-send\netgd-send.py prepare D:\games\mygame\disc.gdi --job D:\netgd\dc1 --slot 12
# 2. Dreamcast で GDmenu から dcload-ip を起動し、netgd-recv を送る（ジョブと同じドライブを /pc/ に）
#    Start dcload-ip from GDmenu, then send netgd-recv (the job's drive as /pc/)
<Dreamcast-Dev-Tools-for-BBA>\scripts\dc_run.ps1 tools\netgd-recv\netgd-recv.elf -PcRoot D:\ -Fast
#    または / or:  dc-tool-ip -t <Dreamcast IP> -c D:\ -f -x tools\netgd-recv\netgd-recv.elf
# 3. 結果を見る（終了コード 0 = 成功、2 = 途中で止まった・再実行で続く、1 = 失敗）
#    Check the result (exit code 0 = done, 2 = stopped, run again to continue, 1 = failed)
py -3 tools\netgd-send\netgd-send.py collect --job D:\netgd\dc1
# 4. 画面の指示どおり Dreamcast をリセット → GDmenu に新しいフォルダが出る
#    Reset the Dreamcast as the screen says -> the new folder shows up in GDmenu
```

- **速さ：** 96 MiB で約 2 分 20 秒、1 GB で約 25〜30 分の見込み。`-f`（`-Fast`）で約 1 割速い。`prepare` が見積もりを出します。 / **Speed:** about 2 min 20 s for 96 MiB, roughly 25–30 min per GB (estimate); `-f` (`-Fast`) is about 10 % faster. `prepare` prints an estimate.
- **安全：** ドライブは書き込みの間（鍵つきの ARM の間）だけ SD を 2 台目のディスクとして見せ、MBR・ブートセクタ・`NETGD.BIT`・`NETGD.OGF`・今出しているイメージへの書き込みは断ります。普段の遊びでは何も変わりません。書いたファイルはドライブがカードから読み直して照合します。 / **Safety:** the drive exposes the card as a second disk only while a keyed session is armed, and refuses writes to the MBR, boot sector, `NETGD.BIT`, `NETGD.OGF` and the image being served. Nothing changes in normal play. Written files are read back from the card by the drive and verified.
- **途中で止まったら：** 電源断・B ボタン・`cancel.req` で止まっても、書きかけのフォルダは GDmenu に出ません。`--mode resume` で作ったジョブなら、同じ手順をもう一度実行すると続きから書きます。 / **If it stops:** after a power cut, the B button or `cancel.req`, the half-written folder stays invisible; with a `--mode resume` job, run the same steps again to continue.
- **dc-tool-ip を強制終了しない**でください（Dreamcast の電源の入れ直しが必要になります）。ときどき PC でカードを `chkdsk` してください。 / **Do not kill dc-tool-ip** (the Dreamcast then needs a power cycle). Check the card with `chkdsk` on a PC now and then.

### 9. 管理ツール一式（SD と VMU を PC から）/ The manager tool suite (SD card and VMUs from the PC)

Dreamcast で管理プログラム [`tools/netgd-mgr`](tools/netgd-mgr/README_ja.md)（HTTP/JSON）を動かし、PC から SD カードの一覧・送信・取り出し・名前の変更・削除・フォルダ作成と、VMU の一覧・バックアップ・書き戻しができます（R219、実機で確認：送信 約 635 KiB/s）。PC 側は [`tools/netgd`](tools/netgd/README_ja.md)：コマンド `netgd`、GUI（PySide6、`README_gui_ja.md`）、Claude Code・Antigravity から使う MCP サーバー（`mcp/README_ja.md`）。

Run the manager [`tools/netgd-mgr`](tools/netgd-mgr/README_ja.md) (HTTP/JSON) on the Dreamcast to list, send, fetch, rename, delete and create folders on the SD card and to list, back up and restore VMUs from the PC (R219, verified on hardware: uploads about 635 KiB/s). PC side: [`tools/netgd`](tools/netgd/README_ja.md) — the `netgd` command, a PySide6 GUI and an MCP server for Claude Code / Antigravity.

```powershell
cd tools\netgd
py -3 -m netgd start          # Dreamcast で dcload-ip を起動しておく / with dcload-ip running on the Dreamcast
py -3 -m netgd ls /
py -3 -m netgd send D:\games\mygame\disc.gdi --slot auto
py -3 -m netgd send "D:\games\Game (Japan)\Game (Japan).cue" --slot auto   # Redump cue/bin
py -3 -m netgd send D:\games\selfboot\game.ccd --slot auto   # .ccd / .mds / .iso は PC で変換して送る / converted on the PC (R248)
py -3 -m netgd convert D:\games\selfboot\game.mds E:\05     # Dreamcast なしで変換だけ / convert only, no Dreamcast
py -3 -m netgd install-mgr --slot 176   # netgd-mgr.cdi を SD に入れて自分のフォルダを保護 / install netgd-mgr on the card
py -3 -m netgd vmu backup a1
py -3 -m netgd end            # 終わったら Dreamcast をリセット / then reset the Dreamcast
py -3 -m netgd.gui            # GUI
```

- **exe：** `tools\netgd\packaging\build_exe.ps1` で `netgd.exe`（コマンド）と `netgd-gui.exe`（GUI）を 1 つのフォルダに作れます（PyInstaller、約 70 MB、Python の無い PC でも動く想定。実機の netgd-mgr を相手に動作確認、R232・R235）。MCP サーバーは今までどおり `py -3` で。 / **exe:** `tools\netgd\packaging\build_exe.ps1` builds `netgd.exe` (CLI) and `netgd-gui.exe` (GUI) into one folder (PyInstaller, ~70 MB; checked against a real netgd-mgr, R232/R235). The MCP server still runs with `py -3`.
- **送信の速さ：** 大きいファイル（1 MiB 以上）は連続した場所をまとめて確保して直接書きます（R231、512 MiB で 496 → 534 KiB/s）。今の上限は 16 KiB ずつ返事を待つやり取りです。電源断の試験を 650 か所あまりで行い、カードの FAT が壊れないことを確認（R233）。 / **Upload speed:** files of 1 MiB or more are allocated contiguously and written directly (R231; 512 MiB went from 496 to 534 KiB/s). The limit now is the one-16-KiB-range-at-a-time exchange. Power-cut sweeps over 650+ cut points keep the FAT consistent (R233).
- **cue/bin のイメージ送信：** 新しい netgd-mgr は `.cue` をイメージと同じジョブで受け取ります。8 MiB ごとの区切りまでは netgd-mgr を起動し直しても続きから送れ、`netgd verify /NN` で確かめられます（R230、R235 実機確認：途中で止めて再起動 → 再開 → 起動）。 / **cue/bin as an image job:** newer netgd-mgr builds take a `.cue` set as an image job; it resumes from the last 8 MiB checkpoint even after netgd-mgr restarts, and `netgd verify /NN` checks it (R230, verified on hardware in R235).

- **保護：** `NETGD.BIT`・`NETGD.OGF`・フォルダ `01`・使用中のイメージは変更・削除できません。大量削除・`GDEMU.ini`・VMU への書き込みには Dreamcast で A の確認が要ります。管理プログラムを操作できるのは最初につないだ PC だけで、Dreamcast で X を 2 秒押すと解除できます。 / **Protection:** `NETGD.BIT`, `NETGD.OGF`, folder `01` and the image in use cannot be changed; bulk deletes, `GDEMU.ini` and VMU writes need A on the Dreamcast. Only the first PC that connects can operate it; hold X for 2 s on the Dreamcast to release it.
- **起動のしかた：** dcload-ip から `netgd start` で送るか、SD のフォルダに置いた小さな CDI（`make cdi`、約 6 MB）を GDmenu から起動します（どちらも実機で確認、R219・R220）。`netgd install-mgr`（GUI の「netgd-mgr を SD に入れる」、MCP の `sd_install_mgr` でも可）で CDI を SD に入れると、Dreamcast で A を押したあとそのフォルダに目印 `NETGD-MGR.TAG` が置かれ、単体で起動したとき自分のフォルダも保護されます（R221 実機確認）。 / **Starting it:** send it from dcload-ip with `netgd start`, or start the small CDI (`make cdi`, about 6 MB) from a folder on the SD card through GDmenu (both verified on hardware, R219/R220). `netgd install-mgr` (also "Install netgd-mgr" in the GUI and `sd_install_mgr` in MCP) copies the CDI to the card and, after A on the Dreamcast, places the `NETGD-MGR.TAG` marker so that folder is protected when started from the card (R221, verified on hardware).
- **ゲーム名：** 各フォルダのゲームの題名を IP.BIN から読んで表示します（`netgd ls --titles`、GUI）。VMU のセーブの日時も表示します。 / **Game titles:** titles are read from each image's IP.BIN (`netgd ls --titles`, the GUI); VMU save dates are shown too.
- **cue/bin：** Redump の `.cue` を渡すと、`.bin` を名前のまま（空白・括弧も可）送り、`disc.cue` を最後に書きます。途中で止めても同じコマンドで続きから送れます（R228 実機確認：1.1 GiB を途中で止めて再開、起動まで）。新しい netgd-mgr ではイメージと同じジョブで送り、フォルダの検証もできます（R230、R235 実機確認）。 / **cue/bin:** pass a Redump `.cue`; the `.bin` files keep their names (spaces and parentheses are fine) and `disc.cue` is written last. Interrupted sends continue with the same command (R228, verified on hardware: 1.1 GiB interrupted, resumed and booted). Newer netgd-mgr builds send them as an image job with folder verification (R230, verified on hardware in R235).
- **VMU：** 書き込みの前に PC へ自動でバックアップし、Dreamcast で A を押したときだけ書きます（R221 実機確認：書き込み・削除・書き戻しがバイト単位で一致）。答えない VMU が挿さっていても起動は 2 秒で進みます（R221・R227）。 / **VMU:** the image is backed up to the PC before every write, and nothing is written until A is pressed on the Dreamcast (R221, verified: write, delete and restore byte-identical). An unresponsive VMU no longer blocks startup (2 s bound, R221/R227).
- **終わったら：** `netgd end`（GUI の「セッション終了」）のあと、Dreamcast の画面が赤くなったらリセットしてください。GDEMU がカードを読み直します。 / **When done:** after `netgd end` (End session in the GUI), reset the Dreamcast when its screen turns red; GDEMU then reads the card again.

### 10. DC TOOLBOX（Dreamcast の画面）/ DC TOOLBOX (on the Dreamcast)

DC TOOLBOX は、ゲームの一覧と道具（SD / VMU Manager、dcload-ip）をまとめた 1 枚のディスクです。SD の空いている番号のフォルダに置き、GDmenu（フォルダ `01`、変更しません）から起動します。道具は一覧で X を押して開きます。画面の写真と操作は[操作ガイド](docs/manual/index.html)、作りと置き方は [`tools/netgd-menu`](tools/netgd-menu/README_ja.md) と [`tools/netgd-mgr`](tools/netgd-mgr/README_ja.md) にあります。

DC TOOLBOX is one disc holding a game list and the tools (SD / VMU Manager, dcload-ip). Put it in a free numbered folder on the SD card and start it from GDmenu (folder `01`, which is not changed). Press X on the list for the tools. Screen pictures and controls are in the [operation manual](docs/manual/index.html); construction and installation are in [`tools/netgd-menu`](tools/netgd-menu/README_ja.md) and [`tools/netgd-mgr`](tools/netgd-mgr/README_ja.md).

- **画面：** 新しいデザイン（DC TOOLBOX と SD / VMU Manager で共通）。ゲームのイメージの `0GDTEX.PVR` からディスクの絵を出します（`NETGD.ART` があればそちら）。 / **Screens:** a new design shared by DC TOOLBOX and SD / VMU Manager, with disc art from the image's `0GDTEX.PVR` (`NETGD.ART` takes priority).
- **言語：** 画面は日本語か英語で、本体の言語の設定に従います。手で切り替えられるのは DC TOOLBOX だけです（情報画面の X）。 / **Language:** Japanese or English following the console's language setting; a manual override exists in DC TOOLBOX only (X on the Information screen).
- **一覧：** 最後に遊んだゲームにカーソル、お気に入り（B）を上に固定、番号順／名前順（Tools の Sort）、複数枚のゲームは 1 行にまとめます。 / **List:** the cursor starts on the last game played, favourites (B) stay on top, sort by number or name (Sort in Tools), and the discs of a multi-disc game share one row.
- **設定の保存：** SD の `/NETGD/MENU.DAT`（SD に書けるファームのみ）。 / **Settings:** kept in `/NETGD/MENU.DAT` on the SD card (firmware that can write the card only).
- **VMU バックアップ：** SD / VMU Manager で十字キーの下を押すと、PC なしで、パッドだけで VMU を SD の `/NETGD/VMU` に保存・書き戻しできます。 / **VMU backup:** D-pad Down in SD / VMU Manager backs a VMU up to `/NETGD/VMU` on the SD card and restores it, with the pad alone and no PC.

> [!NOTE]
> 2026-12-13 に実機で確認したもの：新しい画面、ディスクの絵（ゲーム 3 本）、言語の切り替えが電源を切っても残ること、最後に遊んだゲーム、お気に入りが電源を切っても残ること、並び順の設定の保存（この 3 本では順番そのものは変わりませんでした）、Toolbox からの SD / VMU Manager の起動、A1 の VMU の SD への保存。VMU の書き戻しとその失敗の画面は未確認です（複数枚のまとめ、スクロールバー、名前順は下の 2026-12-14 で確認）。
>
> Verified on hardware on 2026-12-13: the new screens, disc art (three games), the language switch kept across a power-off, the last game played, favourites kept across a power-off, the sort setting being saved (the order itself did not change with these three games), starting SD / VMU Manager from the Toolbox, and backing up the VMU in A1 to the SD card. VMU restore and its failure screens are not verified (multi-disc grouping, the scrollbar and sorting by name were checked on 2026-12-14, below).
>
> 2026-12-14 の版（[v2026.12.14](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/tag/v2026.12.14) の不具合修正版）で実機で確認したもの：`DC-Toolbox.cdi` の起動、お気に入りの保存、PC のコマンドの `netgd`（`send`、読み戻しの照合まで）からの SD 書き込み（内容一致）、一覧のスクロールバー、名前順の並べ替え、複数枚のゲームのまとめとディスクを選ぶ画面（起動できない試験用データで）、PC の GUI の接続・一覧・VMU 表示と PC へのバックアップ。ファームは `NETGD.OGF` を SD カードから更新してゲームの起動を確認しました（このファームは 2026-12-15 の版でも同じです）。
>
> 2026-12-15 の版（[v2026.12.15](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/tag/v2026.12.15)）で実機で確認したもの：PC 用 zip の GUI からのイメージ送信（小さなダミーの GDI と、大きな cue/bin の 1.1 GiB。途中のキャンセルと再開も）、PC 用 zip の GUI でのセーブの追加・削除・バックアップからの復元と、MCP での VMU への書き込み・削除・書き戻し（どちらも予備の VMU で）、本体と地域が違う GD-ROM の DC TOOLBOX からの起動（日本の本体と米国版 1 本で確認。本体の BIOS を通さず起動します。BGM が鳴り、このファームでの CD 音声も確認。起動から 10 秒以上たってからのゲーム中の RESET は DC TOOLBOX に、A+B+X+Y+START は BIOS 画面に戻ります。欧州版（PAL）のディスクは未確認）。**未確認：** SWD で書く `resident.elf`、複数枚のゲームの起動、VMU の書き戻しの失敗の画面（DC 側）、GUI のファームウェア更新の窓からの新しい版の書き込み。
>
> Verified on hardware with the 2026-12-14 bug-fix release ([v2026.12.14](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/tag/v2026.12.14)): booting `DC-Toolbox.cdi`, saving a favourite, writing to the SD card from the PC with the `netgd` command (`send`, with the read-back check; contents matched), the list's scrollbar, sorting by name, multi-disc grouping and the disc selection screen (with unbootable test data), and the PC GUI: connecting, listing, showing the VMU and backing it up to the PC. The firmware was updated from the SD card with `NETGD.OGF` and games started (the 2026-12-15 release has the same firmware).
>
> Verified on hardware with the 2026-12-15 release ([v2026.12.15](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/tag/v2026.12.15)): sending an image from the GUI of the PC zip (a small dummy GDI, and a 1.1 GiB cue/bin with cancel and resume), adding, deleting and restoring saves with the GUI of the PC zip and writing, deleting and restoring a VMU with MCP (both on a spare VMU), and starting a GD-ROM from another region from DC TOOLBOX (checked with a Japanese console and one US disc; the BIOS is not used; its music played, so CD audio works on this firmware; in-game RESET after about 10 seconds returns to DC TOOLBOX and A+B+X+Y+START to the BIOS screen; a European (PAL) disc is not verified). **Not verified:** `resident.elf` flashed over SWD, booting a multi-disc game, the VMU restore failure screens (on the Dreamcast), and writing a new firmware version from the GUI's firmware dialog.

ディスクは DreamSDK のシェルで作ります（出力は `tools/netgd-menu/build/sd/dc-toolbox/`）。CDI には dcload-ip（GPL-2.0-or-later）が入るので、人に渡すときの条件は netgd-menu の README を見てください。

Build the disc in the DreamSDK shell (output in `tools/netgd-menu/build/sd/dc-toolbox/`). The CDI includes dcload-ip (GPL-2.0-or-later); see the netgd-menu README for what to pass along if you give it to someone.

```sh
cd tools/netgd-menu
make tools-bins && make toolsdisc
```

## 今のファームウェアにできること / What the firmware does

コード上の内容です。実機で確認済みなのは上の「状況」の表の項目（BBA 経由の SD への書き込みとファーム更新を含む）で、それ以外（主ファームのセカンダリ IDE ディスク、`GDEMU.CFG`、`0xF9` の更新など）は NetGD としては実機で未確認です。製品の `b4` ビルドは GDI / CDI / cue の配信、`0x52`、CD 音声、ボタンでの次のディスク、`GDEMU.ini`（`open_time`・`detect_time`・`reset_goto`）、起動の逃げ道、BBA の SD 書き込みと更新（`0xE0`）に絞った構成で、この表の全部は載っていません。

Per the code. What is hardware-verified is the "Status" table above (including SD writes and firmware updates over the BBA); the rest (the main firmware's secondary IDE disk, `GDEMU.CFG`, the `0xF9` update path, ...) is not yet verified with NetGD. The product `b4` build is a reduced configuration (GDI / CDI / cue serving, `0x52`, CD audio, next-disc on the button, `GDEMU.ini` with `open_time` / `detect_time` / `reset_goto`, boot escapes, BBA SD writes and updates via `0xE0`) and does not include everything in this table.

| 機能 | 内容 | Feature |
|------|------|---------|
| 起動 | LZMA 圧縮した FPGA ビットストリームを展開しながら FPGA に送り込み、SD カード（MBR + FAT32）を読んで既定のイメージをマウントする | **Boot:** unpacks the LZMA-compressed bitstream straight into the FPGA, reads the SD card (MBR + FAT32) and mounts the default image |
| GD-ROM（プライマリ） | GDI / CDI イメージから `CD_READ` を PIO・DMA で返す。TOC・セッション情報、CD 音声（CDDA）、`START STOP UNIT` による取り出し | **GD-ROM (primary):** serves `CD_READ` from GDI/CDI images over PIO and DMA; TOC and session info, CD audio, eject via `START STOP UNIT` |
| セカンダリ IDE ディスク | SD カード全体を読み書き可能な ATA ディスクとして見せる（LBA28/48、PIO・MWDMA2）。イメージのマウント中は書き込み禁止 | **Secondary IDE disk:** exposes the whole card as a read/write ATA disk (LBA28/48, PIO and MWDMA2); writes are refused while an image is mounted |
| 番号フォルダ | 本家と同じく SD のルートに `01`、`02`… のフォルダを置く。設定ファイル（`GDEMU.CFG`）が無ければ `01`（メニュー）をマウントする | **Numbered folders:** `01`, `02`, … in the card root like the original; without `GDEMU.CFG`, folder `01` (the menu) is mounted |
| イメージ選択 | 本家の切替コマンド `0x52`（GDmenu / openMenu が使う：番号指定、次／前、バージョン）と、独自コマンド `0xE0`（フォルダ名でマウント） | **Image selection:** the original's `0x52` command used by GDmenu / openMenu (by number, next/previous, version) and NetGD's own `0xE0` (mount by folder name) |
| ボタン | `GAME.CFG` に `next` があればそれに従い、無ければ次の番号のフォルダへ（最後の次は `01`、イメージの無いフォルダは飛ばす） | **Button:** follows `GAME.CFG`'s `next`, otherwise steps to the next numbered folder (wrapping to `01`, skipping folders without an image) |
| 設定ファイル | `GDEMU.INI`（本家と同じ。`reset_goto`・`open_time`・`detect_time` に対応）と、NetGD 独自の `GDEMU.CFG`（`image=` で起動時のイメージ） | **Config files:** `GDEMU.INI` like the original (`reset_goto`, `open_time`, `detect_time`) plus NetGD's own `GDEMU.CFG` (`image=` for the power-on image) |
| BBA 書き込み用 | セカンダリへの書き込みセッション（`0xE0` の 6/7/8）、MBR の保護、書き込みデータの FNV-1a、FLUSH CACHE、MWDMA2 | **For BBA writes:** a write session on IMAGE_CTL (`0xE0` 6/7/8), MBR protection, per-command FNV-1a of written data, FLUSH CACHE, MWDMA2 |
| ファーム更新 | セカンダリへの独自コマンド `0xF9` で、RAM 上の更新プログラムに切り替えて書き換える | **Firmware update:** vendor command `0xF9` on the secondary hands over to the RAM-resident updater |

本家との残りの差（活線挿抜など。SD からのファーム更新は上の §6 で対応）は [`docs/research/gdemu6-and-parity.md`](docs/research/gdemu6-and-parity.md) にあります。

Remaining gaps against the original (card hot-swap, …; firmware update from SD is now covered by §6 above) are listed in [`docs/research/gdemu6-and-parity.md`](docs/research/gdemu6-and-parity.md).

## ビルドとテスト / Build and test

必要なもの：Rust（`rustup` が `rust-toolchain.toml` からツールチェーンと `thumbv7m-none-eabi` を入れる）、`xz`、Python 3（FPGA シミュ用）。

Requirements: Rust (`rustup` installs the toolchain and `thumbv7m-none-eabi` from `rust-toolchain.toml`), `xz`, and Python 3 for the FPGA simulations.

```sh
# ファーム（SAM3U4E、v5.5 クローン） / Firmware for SAM3U4E (v5.5 clones)
cd mcu/netgd && cargo build --release

# ファーム（SAM3U2E、GDEMU 6.0 の MCU。製品の b4 ビルドは「クイックスタート」を参照） / Firmware for SAM3U2E (the GDEMU 6.0 MCU; for the product `b4` build see "Quick start")
DEFMT_LOG=off cargo build --release --features sam3u2e

# ホストテスト / Host tests
(cd common/discimg && cargo test)
(cd common/lzma && cargo test)
(cd common/gamecfg && cargo test)
(cd common/psload && cargo test)
(cd tools/gdprobe && sh tests/run_tests.sh)
(cd tools/mksdcard && python tests/test_mksdcard.py)
(cd tools/netgd-send && python -m unittest discover -s tests -v)
(cd tools/fwbackup && FWBACKUP_TEST_WRAPPER=1 python -m unittest discover -s tests -v)
(cd tools/g2bench && sh tests/run_tests.sh)

# CI と同じ確認をまとめて実行（重い） / All CI checks locally (heavy)
sh tools/ci-local/run.sh

# FPGA シミュレーション / FPGA simulations
cd fpga/amaranth
python -m venv amaranth_env && amaranth_env/bin/pip install "amaranth==0.5.8" "amaranth-yosys==0.50.0.0.post123"
amaranth_env/bin/python test.py   # test_cdda.py / test_timing.py / test_top.py も / too
```

- SAM3U2E のフラッシュは余裕が小さいので、`python tools/fwsize/check.py <elf> --gate-2e` で確かめます（上限 122,880 B）。
  Flash is tight on the SAM3U2E: check with `python tools/fwsize/check.py <elf> --gate-2e` (limit 122,880 B).
- `cargo build` で `--target-dir` を変えないでください（リンカの `-Map=target/openmenu.map` が相対パスのため失敗します）。
  Don't pass `--target-dir` to `cargo build`: the linker's `-Map=target/openmenu.map` is a relative path and the link fails.
- Cyclone II のビットストリームは Quartus II 13.0.1 Web Edition をコンテナで動かして作ります（`Containers/QuartusII_x64`、`fpga/build_fpga.sh`）。
  The Cyclone II bitstream is built with Quartus II 13.0.1 Web Edition in a container (`Containers/QuartusII_x64`, `fpga/build_fpga.sh`).
- KallistiOS（Dreamcast）向けのプログラム（`tools/gdprobe` など）は GitHub Actions（`.github/workflows/kos.yaml`）でビルドされます。ビルドされた ELF は `dreamcast-elfs` という artifact からダウンロードできます（ローカルに DreamSDK は要りません）。
  Programs for KallistiOS (Dreamcast), such as `tools/gdprobe`, are built by GitHub Actions (`.github/workflows/kos.yaml`). The built ELFs can be downloaded from the `dreamcast-elfs` artifact (no local DreamSDK needed).
- CI（`.github/workflows/build.yaml`）が、ファームのビルド、ホストテスト、FPGA シミュ、生成済み Verilog の一致をチェックします。
  CI (`.github/workflows/build.yaml`) builds the firmware and runs the host tests, the FPGA simulations, and a check that the committed Verilog matches its source.

書き込み手順（SWD プローブの準備、純正ファームの消去、書き込み）の詳細は [`INSTALL.md`](INSTALL.md)（v5.5 クローン向け、6.0 の注意つき）を参照してください。

Flashing (SWD probe setup, erasing the stock firmware, writing NetGD) is in [`INSTALL.md`](INSTALL.md) (English, for v5.5 clones).

## 資料 / Documents

ほとんどの資料は日本語です。 / Most documents are in Japanese.

| 資料 / Document | 内容 | Contents |
|------|------|----------|
| [`docs/PLAN.md`](docs/PLAN.md) | 計画：目標、フェーズ、役割分担、既知の地雷 | Plan: goals, phases, roles, known pitfalls |
| [`docs/research/LOG.md`](docs/research/LOG.md) | **すべての調査・レビュー・判断の記録** | **Log of every investigation, review and decision** |
| [`docs/research/`](docs/research/) | GDEMU 6.0 と本家機能の調査、web 調査（openMenu の `0x52`、AG16K、KOS g1ata など）、純正 GDEMU の調査フロー | Research on GDEMU 6.0 and the original's features, web findings, the stock-GDEMU probing workflow |
| [`docs/research/ag16k-ps-runs-20261124.md`](docs/research/ag16k-ps-runs-20261124.md) | **B1〜B6 の実機の記録（§41〜§47）：電源投入の起動、GDmenu、CD 音声、v55r** | **Hardware runs B1–B6 (§41–§47): power-on boot, GDmenu, CD audio, v55r** |
| [`docs/research/ag16k-b7-plan.md`](docs/research/ag16k-b7-plan.md) | 純正 5.20 との差と B7（読み込み速度・ボタン・GDEMU.ini ほか）の計画と実機の結果 | Gaps against stock 5.20, the B7 plan (read speed, button, GDEMU.ini and more) and its hardware results |
| [`fpga/v55r-ep2c5/README.md`](fpga/v55r-ep2c5/README.md) | ビットストリーム v55r のソースとビルド | Source and build of bitstream v55r |
| [`docs/research/gdemu60-status-20261123.md`](docs/research/gdemu60-status-20261123.md) | GDEMU 6.0 立ち上げ期（2026-11-23）の実機の状況 | GDEMU 6.0 hardware status during bring-up (2026-11-23) |
| [`docs/research/hw-runbook.md`](docs/research/hw-runbook.md) | 純正 GDEMU での実機試験の手順と結果 | Test procedure and results on the stock GDEMU |
| [`docs/research/g2-transport.md`](docs/research/g2-transport.md) | BBA の転送（KOS の TCP の修正と g2x）の比較 | BBA transport: the KOS TCP fix compared with g2x |
| [`docs/research/gdemu60-install-routes.md`](docs/research/gdemu60-install-routes.md) | GDEMU 6.0 に書き込む経路の検討 | Possible install routes for the GDEMU 6.0 |
| [`docs/research/gdemu60-bringup.md`](docs/research/gdemu60-bringup.md) | GDEMU 6.0 の立ち上げ計画 | GDEMU 6.0 bring-up plan |
| [`docs/design/bba-sd-write.md`](docs/design/bba-sd-write.md) | BBA 経由の SD 書き込みの設計 | Design for writing to the SD card over the BBA |
| [`docs/design/menu-app.md`](docs/design/menu-app.md) | NetGD 専用メニューの設計 | Design of the NetGD menu |
| [`docs/manual/index.html`](docs/manual/index.html) | 画面写真つきの操作ガイド | Operation manual with screen pictures |
| [`tools/netgd-menu/README_ja.md`](tools/netgd-menu/README_ja.md) | DC TOOLBOX・netgd-menu（日本語と英語） | DC TOOLBOX and netgd-menu (Japanese and English) |
| [`tools/netgd-mgr/README_ja.md`](tools/netgd-mgr/README_ja.md) | SD / VMU Manager（日本語と英語） | SD / VMU Manager (Japanese and English) |
| [`docs/design/ui-a.md`](docs/design/ui-a.md) | 新しい画面の設計 | Design of the new screens |
| [`docs/boards/gdemu60/`](docs/boards/gdemu60/) | GDEMU 6.0 基板の写真と部品 | Photos and parts of a GDEMU 6.0 board |
| [`docs/PCB.md`](docs/PCB.md) | v5.5 / v5.15b クローン基板の解析（上流、英語） | Reverse engineering of v5.5 / v5.15b clone boards (upstream, English) |
| [`docs/AddressMapMCU.md`](docs/AddressMapMCU.md) | MCU から見た FPGA レジスタ（英語） | FPGA registers as seen by the MCU (English) |

関連：BBA での実機開発ツール [Dreamcast-Dev-Tools-for-BBA](https://github.com/iwa-kasoutuuuuuka/Dreamcast-Dev-Tools-for-BBA)（G2 の PC 側とプローブの実行に使う）。

Related: [Dreamcast-Dev-Tools-for-BBA](https://github.com/iwa-kasoutuuuuuka/Dreamcast-Dev-Tools-for-BBA), tooling for developing on real hardware over the BBA (used for G2's PC side and for running the probe).

## クレジットとライセンス / Credits and license

- [OpenGDEMU](https://github.com/cepawiel/OpenGDEMU)（Colton Pawielski 氏）— NetGD のフォーク元。上流の目標（イメージの取り出し、セカンダリ IDE ディスク、パス指定の再マウント）は実装に引き継いでいます。
  The project NetGD is forked from; its goals (ejecting images, a secondary IDE disk, remounting by path) carry over into the code.
- [Amaranth](https://github.com/amaranth-lang/amaranth)（BSD-2-Clause）
- [embassy](https://github.com/embassy-rs/embassy)
- Noto Sans JP（Copyright 2014-2021 Adobe、SIL Open Font License 1.1）— DC TOOLBOX と SD / VMU Manager の画面のフォント（[`tools/netgd-ui/fonts/OFL.txt`](tools/netgd-ui/fonts/OFL.txt)）。
  The font of the DC TOOLBOX and SD / VMU Manager screens (SIL Open Font License 1.1).

ライセンスは上流と同じ **GPL-3.0**（[`LICENSE`](LICENSE)）です。画面のフォントのデータ（`tools/netgd-ui/src/ui_font_data.c`）は SIL OFL 1.1 です。帰属表記に漏れがあれば Issue でお知らせください。

Licensed under **GPL-3.0** like upstream ([`LICENSE`](LICENSE)). The screen font data (`tools/netgd-ui/src/ui_font_data.c`) is under the SIL OFL 1.1. If an attribution is missing, please open an issue.
