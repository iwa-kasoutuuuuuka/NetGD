# B1：SD・速い PS・SMC の確認（`ps-b1`、G1 は駆動しない）

2026-11-29、Opus。`docs/research/ag16k-boot-plan.md` §6 B1 の実装と手順。**実機では未実行。**
コード：`mcu/netgd/src/b1.rs`（ファーム）、`common/psload/src/b1.rs`（純粋な部分とホストテスト `tests/b1.rs`）、`tools/pinfind/psmodel.py --b1`。

## 0. 先にやること：N10 の導通（無電源のテスター）

**N10 とは**：`gdemu60-bringup.md` §2-1 の測定表の項目 N10。「SD スロットの 9 本の接点とカード検出・書き込み禁止のスイッチの足 ↔ U1（MCU、ATSAM3U2E）」で、**まだ測っていない**（ag16k-boot-plan.md §2、§7 U7）。B1 は 6.0 で初めて PA3〜PA8（HSMCI）を駆動するので、その前に SD の線が電源や GND とショートしていないことを確かめる。

**条件**：基板を Dreamcast から外し、SD カードを抜き、数分おいて放電させる。テスターは導通（ブザー）か抵抗のレンジ。黒（COM）は GND（SWD ヘッダの 7 番か、SD スロットの金属の外枠）。**U1 の 133〜142 番（137 番 = ERASE）には触れない。**

SD スロット（フルサイズ SD）の接点番号：1 = DAT3、2 = CMD、3 = GND（VSS1）、4 = VDD、5 = CLK、6 = GND（VSS2）、7 = DAT0、8 = DAT1、9 = DAT2。カードの端子の並びは、斜めに切れた角に近い方から 9・1・2・3・4・5・6・7・8 番（スロットの接点も同じ並び）。microSD のスロットなら番号が違うので、その場合は写真を送ってほしい。

| # | 当てる 2 点 | 期待する値 | 違ったら |
|---|---|---|---|
| a | 接点 **4（VDD）** ↔ SWD ヘッダ **1 番（3.3 V）** | 導通（ほぼ 0 Ω、ブザーが鳴る） | 鳴らなければ SD の電源が別の網。記録して B1 は保留 |
| b | 接点 **3** と **6** ↔ GND | 導通（ほぼ 0 Ω） | 記録して保留 |
| c | 接点 **4（VDD）** ↔ GND | **0 Ω ではない**（コンデンサの充電で値が上がっていく、数百 Ω 以上） | 0 Ω なら電源のショート。B1 はしない |
| d | 信号の接点 **1・2・5・7・8・9** ↔ GND | **0 Ω ではない**（保護ダイオード越しの数百 kΩ〜MΩ、赤黒を入れ替えた値も記録） | 0 Ω ならその線は GND とショート。B1 はしない |
| e | 同じ 6 本 ↔ ヘッダ 1 番（3.3 V） | **0 Ω ではない**。10〜100 kΩ 前後ならプルアップの抵抗（値を記録） | 0 Ω なら 3.3 V とショート。B1 はしない |
| f | 隣り合う接点どうし（9-1、1-2、2-3 … 7-8） | どれも 0 Ω ではない | ショート。B1 はしない |
| g（任意） | 信号の接点 ↔ U1 のピン：CLK = **PA3**、CMD = **PA4**、DAT0〜DAT3 = **PA5〜PA8**（接点 7・8・9・1）。ピン番号はデータシート表 4-1（LQFP-144）で引く（リポジトリにまだ書いていない） | 導通（ほぼ 0 Ω、またはダンピング抵抗の 22〜100 Ω 程度） | 別のピンなら記録（HSMCI は SAM3U ではこのピンにしか出ないので、合わなければ B1 の SD は動かない） |
| h（任意） | カード検出のスイッチの足 ↔ GND を、カードを差した状態と抜いた状態で | どちらか一方だけ導通 | 記録。さらにその足 ↔ U1 の **PA1**（表 4-1）。census では PA1 が抜き差しに反応した |

- a〜f がすべて期待どおりなら B1 を進めてよい（g・h は情報。B1 自身もログで `PF b1 cd pa1=` を出す）。
- 結果（値・赤黒を入れ替えた値）は表にして送ってほしい。LOG と `docs/boards/gdemu60/README.md` に転記する。

## 1. B1 のビルドがすること

| 段 | 中身 | 駆動する線 |
|---|---|---|
| arm | GPBR3 が `PFGO` のときだけ走る（`PFRN` に書き換えてから）。GPBR2 = バリアント（知らないビットは止まる、何も駆動しない） | なし |
| (a) SD | HSMCI の初期化（400 kHz で CMD0〜CMD7、ACMD6 で 4 ビット、そのあと 12 MHz。バリアント bit 3 で 24 MHz）、CID / CSD、FAT32、ルートの一覧（32 件まで）、`NETGD.BIT` の長さ・POSIX cksum・CRC-32（v55s と一致しなければ止まる）、読みの速さ（2048 ブロック）、フォルダ `01` の `.GDI` の先頭 3 トラックの、先頭 16 セクタ（生のセクタ）の CRC-32。**読むだけ**（CMD17 だけ。SDSC のカードは止まる） | PA3〜PA8（HSMCI）。PA1 は読むだけ |
| (b) PS | `NETGD.BIT` から v55s を、ハーネスと同じ全量ロード（`psload::sweep10::load_measure`：nCONFIG / nSTATUS の握手、CONF_DONE を予測のクロック ±8 で確認、ファイルの残り、512 クロック、そのあと nCONFIG Low）で、段階 0 から順に速く（下の表）。最初に失敗した段階で止める。セクタは CRC が (a) の値と一致したものだけを送る | PA23〜PA25（ハーネスと同じ） |
| (c) バス | いちばん速く通った段階でもう 1 回ロードし、その保持中に：PCK0（PA21、48 MHz）、wrapper（PA26 Low）で g1gate の ID・版・状態・walking 1、コマンドは **0xB3（clear）と 0xB4（core_run）だけ**、PA30 High（コアのリセット解除）、core モード（PA26 High）で ID 0xC0DE（dev0 / dev1）、slot 4 の 35 語の書き込み試験、読み FIFO への押し込みと語数（slot 10）。まずビットバン（ハーネスと同じ時間）、次に SAM3U の SMC で T0 → T1 → T2、SMC では DMAC の 4080 語も。食い違えば SMC をやめて、ビットバンでもう一度確かめる。終わりに 0xB5・0xB2、PA30 Low、全部の線を起動時の状態に戻し、nCONFIG Low | SMC の 29 本（A1〜A8、D0〜D15、NCS3、NRD、NWE、NBS0、NBS1）、PA26、PA30、PA21 |

- **R14（PA28）には一度も触らない**（入力のまま。FPGA とマイコンのプルアップで High = g1gate の master は放された状態）。g1gate はグループの許可（0xB9〜0xBE）に R14 Low を要るので、**G1 側の出力はどれも有効にできない**。ファームにもグループのコマンドは無い（`psload::b1::access_ok` が 0xB2〜0xB5 以外のコマンドを拒み、ホストテストで全アドレスを確認）。
- SMC は wrapper モードで 0x40 未満しか読まない（0x40 以上の読みは g1gate のコマンドになる）。コマンドはビットバンだけ。
- 安全の作り（ハーネスと同じ）：arm を使い切るまで何も駆動しない、nCONFIG は Low に引くだけ、DCLK / DATA0 は握手のあとだけ出力、SysTick の期限（全体 120 s、ロード 15 s、保持 1 s / バス試験 15 s）・panic・HardFault・既定の割り込みで、バスの線を戻してから nCONFIG Low。
- ビットストリームはフラッシュに入れない（SD から）。ファームのフラッシュは **39,304 B**。

### PS の段階（バリアント bits 2:0 = 試す最大の段階）

| 段階 | 1 ビットの no-op（DCLK Low / DATA / DCLK High） | 見込み |
|---|---|---|
| 0 | 12 / 12 / 25 | ハーネスの `ps-slow` と同じ（約 2.5 µs / ビット、約 400 kHz） |
| 1 | 6 / 6 / 12 | 約 2 倍 |
| 2 | 3 / 3 / 6 | 約 4 倍 |
| 3 | 1 / 1 / 2 | 約 8 倍 |
| 4 | 0 / 0 / 0 | 計画の約 6.4 MHz（6.0 では未経験） |

各段階のログに、SD の読み込みの時間を除いた 1 ビットの ns（`ns_bit=`）が出る。

### SMC のタイミング（v55s.v:44-47 から。MCK 96 MHz、1 サイクル 10.4 ns）

v55s の前提：ADDR / D はストローブの 100 ns 以上前から安定、NWE / NRE の Low は 100 ns 以上、ストローブの間は 150 ns 以上、コアの読みのデータは NRE から約 105 ns。読みのストローブはこれに 40 ns（同期の 1 クロック + パッド）を足した 145 ns 以上にした。NCS3 はサイクルの頭で下げ、ストローブが上がってから 2 サイクル以上あとに上げる。

| | setup | ストローブ | NCS3 | サイクル | TDF | 1 語 |
|---|---|---|---|---|---|---|
| T0 | 12（125 ns） | 24（250 ns） | 40 | 60 | 8 | 625 ns |
| T1 | 10（104 ns） | 16（166 ns） | 29 | 44 | 4 | 458 ns（計画の約 0.42 µs） |
| T2 | 10（104 ns） | 16（166 ns） | 28 | 32 | 2 | 333 ns（ストローブの間 166 ns） |

主ファームの今の値（setup 1、pulse 8、cycle 12）は v55s には短すぎる（ag16k-boot-plan.md §4）。

### バリアント（GPBR2 = 0x400E1298）

| ビット | 意味 | 既定 0 |
|---|---|---|
| 2:0 | PS の最大の段階（0〜4、5〜7 は拒否） | 段階 0 だけ |
| 3 | SD のクロック 24 MHz | 12 MHz |
| 5:4 | SMC の最大のタイミング（0〜2、3 は拒否） | T0 だけ |
| 6 | SMC を使わない（ビットバンだけ） | 使う |
| 7 | バス試験をしない（(a) と (b) だけ） | する |
| 8 | DMAC の押し込みをしない | する |
| 31:9 | 予約（0） | |

- **初回のおすすめ：`0x00000024`**（PS 段階 0〜4、SMC T0〜T2、DMAC あり、SD 12 MHz）。慎重にいくなら `0x00000000`（ハーネスの速さ、SMC T0 だけ）。

## 2. SD カードの用意

- SDHC / SDXC（4 GB 以上）、**FAT32**（exFAT・FAT16 は不可）。今のカードの中身は消さない。ファームは読むだけだが、**別のカードを推奨**（§7 U6）。
- ルートに `NETGD.BIT`：`H:\OpenGDEmu-ep2c5\out-ci\v55s-run1\v55s-ep2c5-rbf\v55s.rbf` を**名前を変えてそのまま**コピー（ヘッダは付けない。87,019 B、SHA-256 `7a09df72…9fcc`、CRC-32 `afef43f9`）。ほかのファイルなら B1 は何もロードせずに止まる。
- フォルダ `01` に GDI 一式（`.gdi` とトラックのファイル）があればその先頭を読む。**`.gdi` が無くてもよい**（例：ユーザーのいつものカードは `01` = `GDmenu_v0.6.cdi` だけ）。その場合は `PF b1 gdi r=2` を出して GDI の部分を飛ばし（psmodel は WARN）、代わりに `01` の最初の `.cdi` の先頭 64 ブロック（32 KB）の CRC-32 を 1 つ出す（`PF b1 cdi`、psmodel は INFO。`--gdi` に `01` のコピーを渡すと 8.3 名で照合）。**カードへの書き込みは一切しない**（書き込みのコードはリンクされていない：ELF に write_block 系の関数が無いことを確認）ので、いつものカードを読むだけで使ってよい。B1 は `.gdi` の先頭 3 トラックの先頭 16 セクタを読むだけ。自作の試験イメージ（G1）でも、手持ちの GDI でもよい。トラックのファイル名は 8.3 でも長い名前でもよい。
- 同じフォルダを PC にも置いておくと、psmodel がセクタの CRC を照合できる（`--gdi`）。

```powershell
Copy-Item H:\OpenGDEmu-ep2c5\out-ci\v55s-run1\v55s-ep2c5-rbf\v55s.rbf E:\NETGD.BIT     # E: = SD カード
(Get-FileHash E:\NETGD.BIT).Hash                                                          # 7A09DF72B0B0FD3667146FE47106290FE09A81D0FDAD10949410B27557CF9FCC
```

## 3. 実行の手順（PowerShell 5.1）

- 基板は Dreamcast に付けたまま、Dreamcast の電源を入れて BIOS のメニューの状態にする（DC_RSTn が High でないと、コアがリセットに保たれて (c) のコアの試験が判定できない。psmodel は「判定しない」の WARN を出す）。テレビは何も変わらないはず（G1 は何も駆動しない）。
- 1 回の実行は約 20〜30 s。

```powershell
$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'
$E = 'H:\OpenGDEmu-b1\tools\pinfind\out\b1v0.elf'
probe-rs download @P --verify --binary-format elf $E                                     # 最初の 1 回だけ
probe-rs write @P b32 0x400E1298 0x00000024                                              # バリアント（毎回）
probe-rs write @P b32 0x400E129C 0x4F474650; if ($?) { probe-rs reset @P }               # arm + リセット
probe-rs attach @P $E | Tee-Object -FilePath b1-1.log                                    # PF b1 ... / 最後に PF b1 end
probe-rs read @P b32 0x400E1298 1                                                        # 0 を期待（ファームが消した）
python tools/pinfind/psmodel.py --b1 --strict --rbf H:\OpenGDEmu-ep2c5\out-ci\v55s-run1\v55s-ep2c5-rbf\v55s.rbf --gdi <PC の 01 のコピー> --log b1-1.log
```

- ELF：`tools/pinfind/out/b1v0.elf`（コミットしない）。SHA-256 `4cdeeaf3a6d18b5bcfedd1c7acaf49951fbdde921dabd4b51e35e4dbddb715d3`、フラッシュ 39,304 B。
- ビルド：`cd mcu/netgd && DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-b1`（4 KB 未満の RTT と `DEFMT_LOG=off` は build.rs が拒む）。
- テレビの様子と、ログの最後の `PF b1 end why=` を教えてほしい。

## 4. ログと psmodel の確かめること

| ログの行 | psmodel `--b1` の判定 |
|---|---|
| `PF b1 cfg` / `PF var=` / `PF armed` / `PF b1 var` | 像の長さ・cksum・CRC-32・CONF_DONE のクロックが `psload::b1` と一致、arm を使った、バリアントが既知で、ファームの解釈が psmodel と同じ |
| `PF b1 cd` | PA1 のレベル（INFO。どちらが「挿入」かは未確定） |
| `PF b1 sd` | 初期化成功、SDHC / SDXC、4 ビット、クロックがバリアントの値以下。CID / CSD を表示 |
| `PF b1 fat` / `dir` / `dirs` | FAT32、ルートの一覧 |
| `PF b1 bit` | `NETGD.BIT` があり、全部写像でき、読めて、長さ・cksum・CRC-32 が v55s。`--rbf` を付けると PC 側のファイルも同じか確かめる |
| `PF b1 rate` | 2048 ブロックで読みの失敗・CRC の食い違いが 0。KB/s を表示 |
| `PF b1 gdi` / `trk` / `sec` | GDI があれば各トラックが読めたか。`--gdi` で PC のコピーのセクタの CRC と照合 |
| `PF b1 ps` | 段階ごとに CONF_DONE（r=1）、予測クロック ±8（dok）、残り（rc=1）と 512 クロック（xc=1）で nSTATUS High、期限なし。`ns_bit` と相当する DCLK。nCONFIG Low のあとの状態線 |
| `PF b1 stages` | バリアントの最大か、最初の失敗の手前まで進んだか（best） |
| `PF b1 bus` / `pre` | 最初の g1gate：H16 生きている・wrapper・**R14 を握っていない**・core_run なし。0xB4 のあと core_run。終わりに core_run なし。g1gate の ID・版・walking 1 |
| `PF b1 wrap` / `pass` | 方式ごと（how=255 ビットバン、0〜2 = SMC T0〜T2）：wrapper の語、グループ 0、コアの ID、slot 4 の 35/35、FIFO 0 → 押した数、DMAC 0 → 4080、SMC の語がビットバンと同じ。DC_RSTn Low ならコアの項目は判定しない。Dreamcast の書き込み・リセットの数が変わったら WARN |
| `PF b1 speed` | 方式ごとの語 / 秒（wrapper の読み、slot 4 の書き＋読み、FIFO の押し込み、DMAC）と、ビットバンとの倍率（INFO） |
| `PF b1 end` | ファームの判定 why=0、nCONFIG Low、CONF_DONE Low、線が起動時の状態、期限切れなし |

- 表だけの確認（ログなし）：`python tools/pinfind/psmodel.py --b1` は、SMC の 3 つのタイミングが v55s の条件を満たすか、段階 0 がハーネスの速さかを独立に計算する。

## 5. 未確認・危険（Sonnet の書き込み前レビュー向け）

1. **6.0 で HSMCI を駆動するのは初めて**（PA3〜PA8）。§0 の N10 を先に。SD の線が FPGA にもつながっていた場合（計画は「FPGA は通らない」と推定）、v55s の未使用ピンは入力なので害は小さいが、未確認。
2. **SMC は push-pull で D0〜D15 を High にも駆動する**（ハーネスの D はオープンドレインだけ）。v55s が D を出すのは「生の NCS & NRE が Low」かつ「同期した読み」のときだけで（v55s.v:116-123）、SMC の書き込み中は NRD を High に駆動しているので、ぶつからない見込み。A / NCS / NRD / NWE / NBS は run6c1 から push-pull で実績あり。SMC の書き込みでは NBS0/1 も Low になる（run6b3 でビットバンは High にした）。v55s は書き込みで NBS を見ず、読みのゲートは NRE なので問題ない見込み。
3. SMC のタイミングは計算だけ。T2 は NCS3 の High が約 42 ns と短く、v55s のフィルタが NCS の切れ目を見落とすことがありうる（書き込みと読みの区切りは NWE / NRE なので影響しない見込み）。食い違えばファームは SMC を止めてビットバンで確かめ直す。
4. **速い DCLK（段階 1〜4）は 6.0 で未経験**。失敗はハーネスと同じく nSTATUS / CONF_DONE の監視で止まり、その段階で打ち切る。SD の読み（1 セクタ約 0.1〜0.3 ms）のあいだ DCLK は止まる（LZMA の展開でも止まっていたので PS では問題ない見込み）。
5. ハーネスにあった「本番ロードの前のゲート（短い試行 2 回）」は B1 には無い。v55s の全量ロードは run6 系で何度も通っているので省いた。最初の握手で PA25 → PB2 を確かめるのは同じ。
6. FIFO の試験はコアのリセット（PA30 Low）で空にしてから行う。Dreamcast がコマンドを書くと FIFO が消える（`ide_device.py`）ので、g1gate の書き込みの数（0x14）が変わったら WARN にしている。
7. 読み FIFO にデータを入れたままにしない（最後に PA30 Low でコアをリセット、0xB2）。グループは一度も有効にしていないので、ホストからは何も見えない。
8. SDSC（2 GB 以下）のカードは止まる（ブロック番地とバイト番地の違い。主ファームと同じ前提）。

### 5.1 Sonnet のレビュー（060c87b5）を受けて直したこと（4b9d967f と次のコミット）

- **D0〜D15 のマルチドライブ**：ビットバンでオープンドレイン（MDER）にした D を、SMC に渡すときに MDDR で戻すようにした（SAM3U のマルチドライブは周辺機能が駆動するピンにも効くので、そのままだと SMC の書き込みは Low にしか引けず、T0〜T2 の結果が意味を持たなかった）。PIO に戻すときに MDER。push-pull が安全な理由は上の 2（v55s.v:116-123：D を出すのは生の NCS3 と NRD がともに Low のときだけ）。
- **SMC を外す前に書き込みを終わらせる**：DMAC のチャネル 0 を止め、DSB のあと語 0（wrapper の ID か、コアの HW_INFO。どちらも副作用なし）を 1 回読んでから PIO に戻す。期限・panic の経路も同じ。
- **止めるときの順番**：バスを静かにする（SMC を外す、PA26 Low、PA30 Low = コアをリセット）→ DCLK / DATA0 を入力、nCONFIG Low → そのあとで線を起動時の状態（PA30 / PA26 はプルアップの入力）に戻す。FPGA がコンフィグされたままコアがリセットから出ることはない。通常の終わりも同じで、線を戻すのはロードが nCONFIG を Low にしたあと。
- **DMAC の待ちに上限**：`dmac::wait_done` は使わず、1 チャンク 10 ms と期限で打ち切る（チャネルを止めて ab=10）。`push_halfwords` の中の待ちは、直前に空いたことを確かめるので回らない。`embassy-atsam3` は変えていない（主ファームのイメージはそのまま）。
- **そのほか**：`ps-b1` と `sd-highspeed` / `sd-multiblock` / `sd-fast` の組み合わせは compile_error。終わり（halt）で PA3〜PA8 を PIO の入力に戻す。

## 6. 次

- B1 の結果で、B3（`ps-run6h`）に使う PS の速さと SMC のタイミング（または速い積み込み）を決める。B3 は v55s を `NETGD.BIT` から読み（埋め込みなし）、この B1 の SD・FAT・SMC のコードをそのまま使う。
