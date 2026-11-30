# B4：製品の形のファームで、電源投入から SD の GDI を起動する（feature `b4`）

2026-11-29、Opus。`ag16k-boot-plan.md` §6 B4 の実装と手順。b4v0 は実機で電源投入から gd_b0hello を起動した（runs §42）。**b4v1（§12：消えない記録・SD の再初期化・CDI）は実機では未実行。**
ブランチ build/netgd-b4（build/pinfind-stage0 9478b018 から）。コード：`mcu/netgd/src/b4.rs`（全体・PS・止め方）、`b4_card.rs`（SD・FAT・NETGD.BIT・GDI・セクタの窓）、`b4_bus.rs`（SMC のバス・R14・PA26・PA30・PCK0・DMAC）、`b4_srv.rs`（g1gate_p の立ち上げと応答）、`common/psload/src/b4.rs`（純粋な部分。ホストテスト `tests/b4.rs`、`tests/sweep10.rs` の `b4_load_keep_*`）、`tools/pinfind/psmodel.py --b4`。

## 0. 要点

- **arm なし。電源投入で走る最初のビルド**（U3）。0x80000 に単独で書く（常駐部なし）。ビットストリームは SD の `NETGD.BIT`（v55p）で、ELF には入れない。
- 応答は **B3 のハーネスの手順をそのまま移植**（実機で GD の homebrew を起動した道、runs §41）。答えの中身は同じ純粋なプランナー `psload::run6h::plan_h`（B3 の既定の語 0 = GD、0x71 は CHECK 5/20/00、REQ_MODE は `"NETGD   Rev 5.00E21129"`）。
- 変えたのは「製品として電源が切れるまで動かす」ための部分だけ：バスは全部 SMC（ビットバンなし）、v55p なのでグループは 1 回開ければよい（500 ms の開け直しなし）、時間・コマンド数・DC_RSTn の回数の上限なし、E-pre の試験（BIOS のポーリングが要る）なし。
- フラッシュ **47,048 B**（128 KB の 36 %）。RAM：.data 632 + .bss 1,484 + RTT 4,096 B（SRAM0）、SRAM1 12,036 B。

## 1. 主ファームの IDE（ide.rs）か、ハーネスの移植か

**ハーネスの応答を主ファームのビルドに移植した**（`b4` は `pinfind` を使わない、主ファームの別の入口）。理由：

| | ide.rs（主ファーム） | ハーネスの移植（採用） |
|---|---|---|
| 6.0 の実機 | 一度も動いていない（v5.5 の上流のみ） | B3 で TOC・IP.BIN・1ST_READ（99 セクタを 1 回の DMA）・KOS の再初期化まで通った |
| 答えの中身 | REQ_MODE は純正の記録（`"SE"`、`"Rev 6.42"`）、0x71 は純正の 6 バイト（ide.rs:4827-4834）→ U5・D-1 に反する | 自前の名前 + `"Rev 5.00"`、0x71 は CHECK（U5・D-1） |
| 細部 | NOP・DEVICE RESET・DMA の流れ・副デバイス（カード全体を見せる、書き込みの経路あり）が B3 と別 | 実機で通った順序のまま |
| 量 | 5,043 行 + CDDA・ボタン・メニュー | 応答 約 1,000 行（純粋な部分は既存でテスト済み） |

ハーネスのファイルをそのまま組み込む案（`ps-run6h` に B4 の入口を足す）は採らなかった：PS のロードの「hold」の中で全部が走る作り、AG16K / stage-0 のゲート、E-pre（BIOS が AltStatus を読んでいないと ab）、120 s の上限、ビットバン（1 語 258 µs）が全部ついてくる。

## 2. 起動の流れ

| 段 | 中身 | 見込み |
|---|---|---|
| 1 | PS の 5 本とボタン（PA20）を入力・プルアップに。GPBR4 / GPBR5 を読む。`PF b4 cfg` | 0 ms |
| 2 | 逃げ道 (c)(b)（§3）。どれかなら何も駆動せずに止まる | +40 ms（ボタンを 10 ms ごとに 5 回） |
| 3 | SD（HSMCI 4 ビット 12 MHz、SDHC / SDXC のみ、CMD17 だけ）、FAT32、`NETGD.BIT` = v55p（長さ 82,373・cksum 143098937・CRC-32 0xDA7C3F9C、セクタごとの CRC を保持）、フォルダの `.GDI` とトラック | 約 0.5 s |
| 4 | GPBR4 = `B4RN`。v55p を PS（B1 / B3 の段階 4 = 683 ns/ビット、`load_keep`：CONF_DONE が予測 658,967 ±許容、ファイルの残りと 512 クロック、nCONFIG は放したまま） | 約 0.6 s |
| 5 | 10 ms 待ち、SMC（§4）と DMAC、PA26 / PA30 Low。g1gate_p の ID 0x5C55 / VERSION 0x0002、PCK0（H16）、0xB3、0xB4（core_run）、PA30 High、0xC0DE（dev0 / dev1）、コアの 0x80 → 0x50（約 175 ms）、SECNR（GD、待機）・ERROR 0、R14 Low、0xB3、グループ 4 / 1 / 5（0xBC / 0xB9 / 0xBD）、0x1A の確認。`PF b4 up` | 約 0.2 s |
| 6 | 応答（100 µs ごとに slot 0 を見る）。電源が切れるまで | 電源投入から約 1.5 s でドライブが見える |

- 最初の DMA のデータ相でグループ 2（DMARQ、0xBA）を開ける。v55p では切れないので、その後は開けたまま（B3 は毎回開け、約 2.8 s で切れていた）。グループ 3（IORDY）と 6（音声）は開けない。
- 500 ms ごと（コマンドの合間だけ、データ相の中ではしない）に wrapper モードで健康診断：fault・R14・H16・core_run・seen_mdrop、グループ（0x1A）、DC_RSTn の立ち下がり（0x16、数えるだけ）、休止中の DMACKn High / DMARQ Low（DC_RSTn が Low の間と立ち下がりから 3 s は見ない）、DMACK の立ち下がり（0x15、数えるだけ）、衝突の食い違い（0x0F、ログだけ）。

## 3. 逃げ道（U3）とレジスタ

| | 条件 | 動き |
|---|---|---|
| (c) | GPBR4 が `B4RN`（0x4E523442、前の回が駆動中にリセットされた）か `B4FL`（0x4C463442、前の回が fault / panic で止まった） | 何も駆動しない。**GPBR4 は書き換えない**（電源を切るか、ホストが 0 を書くまで逃げ続ける） |
| (b) | ボタン（PA20、押すと Low）が 10 ms おき 5 回とも Low | 何も駆動しない |
| (a) | SD の初期化、SDHC でない、FAT32 でない、`NETGD.BIT` がない / v55p でない、PS が予測どおりに終わらない、フォルダ・`.GDI`・トラックのファイルがない、グループの前のバスの立ち上げの失敗 | 何も駆動しない（PS の後なら nCONFIG Low）。GPBR4 = `B4SP`（0x50533442、次は普通に起動する） |

- **GPBR4（0x400E12A0）= 走っている印**、**GPBR5（0x400E12A4）= ホストの上書き**。GPBR0 / 1 は常駐部、GPBR2 / 3 はハーネス（ag16k-ps-plan-runE.md:321-323）で、4 / 5 はどこも使っていない。
- GPBR5 の形：`0xB4` が 31:24、フォルダ 1〜99 が 6:0（0 = ビルドの既定）、bit 8 = SMC を B1 の T2 に、bit 9 = ATA NOP を ABRT（`VH_NOP_ABRT`）。ほかのビットが立っている語・0・知らない語は無視して既定で走る（`psload::b4::cfg`）。ファームは GPBR5 に書かない。
- フォルダの既定：GPBR5 → ビルド時の `NETGD_B4_DIR`（1〜99、なし / 空 = 01）。SMC の既定：GPBR5 の bit 8 → ビルド時の `NETGD_B4_SMC=t2`（なし = v55p の値）。
- **バックアップ領域の電源**：6.0 の VDDBU が主電源とつながっていれば、電源を切ると GPBR は 0 に戻る（未確認）。最初の `PF b4 cfg` の `gpbr4=` で分かる。戻らない場合、(c) は電源を切っても消えない（ホストが 0 を書く）。
- 駆動しているときの止め方（service の止まり、panic、HardFault、既定のハンドラ、SysTick の心拍 10 s）：**R14 を最初に放す** → DMAC 停止・SMC の最後の書き込みを待って線を PIO に → PA30 Low・PA26 Low → DCLK / DATA0 を入力・nCONFIG Low → 線を起動時の状態に → GPBR4 = `B4FL` → RTT を読めるまま停止。

### 止める条件 / 止めない条件（B3 との違い）

- 止める（`PF b4 stop ab=`）：g1gate_p の fault（1）、R14 / グループが消えた（2）、H16（3）、core_run（4）、モード切替の読み戻し（5）、バスのガード（6）、コアへの書き込みが入らない（7、ホストのリセット中は除く）、心拍（8）、休止中の DMACKn Low / DMARQ High（11）、DMA の中で FIFO の量が 2 回続けて増えた（12）、パケットの 6 語・SET_MODE・PIO の押し込みが数えたとおりでない（14〜16、ホストが先に進んだ場合は除く）。
- 止めない（数える、ホストが同じコマンドを出し直す）：PIO のデータの引き取り・SET_MODE のデータが 2 s 来ない（B3 は 100 ms / 50 ms で ab）、DMA の開始 5 s・停滞 5 s・全体の時間（B3 と同じ）、SMC の押し込みの食い違い（B3 はビットバンに切り替え。B4 は完了なしで終える）、dev1 へのコマンド（B3 は ab 55）、RESET_SEEN なしの SECNR の消失（書き直す。B3 は ab 56）、SRST / DC_RSTn の長いリセット（B3 は 3 s で ab）、DC_RSTn の回数（B3 は 8 回まで）、完了の INTRQ が 50 ms で下がらない（B3 と同じく続ける）。
- プランナーの Stop（B4 の語では起きない）は CHECK 5/24/00 で答える。

## 4. v55p との契約（fpga/v55p-ep2c5/README.md §2）

- SMC（NCS3）既定：書き込み setup 2 / pulse 8 / cycle 16、読み出し 2 / 16 / 24 MCK、NCS は strobe と同じ、MODE3 = NRD / NWE、16 ビット、TDF 2（`psload::b4::SMC_P`、tb の下限をホストテストで確認）。代わり：B1 の T2（setup 10 / pulse 16 / NCS 28 / cycle 32、v55s で実機確認済み、v55p の下限も満たす）。
- wrapper の読みとコマンド（0x40 以上の読み）も SMC。許すコマンドは 0xB2・0xB3・0xB4・0xB8・0xB9・0xBA・0xBC・0xBD だけ（`b4_bus::cmd_ok`）。コアのスロットは読み 0〜27・0x80・0x8C、書き 0・1・3・5・6・7・9・13・19 だけ。
- D0〜D15 は SMC が両方向に駆動（マルチドライブ・プルアップ off）。v55p は生の NCS3 と NRD が両方 Low の間しか D を出さない。
- **B1 は wrapper のコマンドを SMC で出したことがない**（ビットバンだけ）。v55p の tb は SMC のタイミングのコマンドでグループを開けている。

## 5. ログ（defmt RTT、4 KB。DEFMT_LOG=off は build.rs が拒む）

| 行 | 中身 |
|---|---|
| `PF b4 cfg` | 像の数値、フォルダ・既定・上書きの有無・T2・NOP、GPBR4 / GPBR5 |
| `PF b4 boot` | ボタンの Low の回数、逃げ道 |
| `PF b4 sd / fat / bit / trk / gdi` | B3 と同じ形（`b3` → `b4`） |
| `PF b4 ps` | PS の結果（clk、pred、dok、rest / extra、ok、ms） |
| `PF b4 up` | 立ち上げの ms、コアの準備 ms、0x02・0x1A・0x1B、SECNR、0x15・0x16・0x0F |
| `PF b4 x` | コマンドごと：k、時刻、CMD|FEATURES、パケット 6 語、act（0〜5 = E2、6 = DMA、9 = DEVICE RESET）、状態のビット、再試行、バイト数、CHECK の内容、CRC-32、INTRQ µs、SECNR |
| `PF b4 r` | DMA の読みごと：B3 の `PF b3 r` と同じ 23 語（`run6h::R_*`、res・CRC・塊・SD / 押し込み / 最初の語 / 空まで） |
| `PF b4 rstn / mis / dmack / secnr / hl` | 健康診断で見たもの |
| `PF b4 sum` | 10 s ごとと止まるとき：計数（`psload::b4::C_*` 23 個） |
| `PF b4 stop` / `PF b4 end` | 止まった理由（ab）、逃げ道（esc）、GPBR4 |

`python tools/pinfind/psmodel.py --b4 --strict --gdi <フォルダのローカルのコピー> --log b4.log`：像・逃げ道・SD・NETGD.BIT・PS・立ち上げ、DMA の読みごとの CRC-32 と GET_TOC の CRC を `--gdi` と照合、1ST_READ（FAD ≥ 450000）、計数、止まり。`--rbf v55p.rbf` で手元の rbf も照合。ホストテスト：`tools/pinfind/tests/test_psmodel.py` の `B4`。

## 6. ビルドと ELF（コミットしない、tools/pinfind/out/）

```
cd mcu/netgd
NETGD_B4_DIR=12 DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4
```

| ELF | 中身 | sha256 | フラッシュ |
|---|---|---|---|
| `b4v0.elf` | 既定フォルダ 12、SMC は v55p の値 | `e09bbd4ba1ecd64c62c92fea2ddc4e2a8ef34b6bce8a26351ff50d41d83ea729` | 47,048 B |
| `b4v0-t2.elf` | 既定フォルダ 12、SMC は T2（`NETGD_B4_SMC=t2`） | `417bd4ba85a362ad3d013b0579e63ef0671c471b9341f12a2e7911ff19746fa5` | 47,052 B |
| `b4v0-d01.elf` | 既定フォルダ 01（製品の既定）、v55p の値 | `c874f6c91b37aff21da042735f7404f5cc249d7907cfcde6c419b71c8982b3de` | 47,048 B |

- ソースはコミット 3e3c6e3b（`b4: build-time NETGD_B4_SMC=t2 default`）。

- SD のカードの書き込みの関数（`write_block`・`write_multi*`）はリンクされていない（ELF のシンボル表で確認）。

## 7. 実行の手順（PowerShell 5.1）

SD はユーザーのいつものカード（ルートに `NETGD.BIT` = **v55p.rbf**、12 = gd_b0hello）。**今のカードの `NETGD.BIT` は v55s（B1 / B3 用）なので、v55p に差し替える必要がある**（§10 の U-B4-1）。

```powershell
$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'
$E = 'H:\OpenGDEmu-b4\tools\pinfind\out\b4v0.elf'
probe-rs download @P --verify --binary-format elf $E                  # 書き込み（Sonnet のレビューのあと）
probe-rs write @P b32 0x400E12A0 0x00000000                           # GPBR4 を 0（前の回の印を消す）
probe-rs write @P b32 0x400E12A4 0xB400000C                           # GPBR5 = フォルダ 12（b4v0 は既定も 12）
probe-rs reset @P
probe-rs attach @P $E | Tee-Object -FilePath b4-1.log                # PF b4 ... を記録
python tools/pinfind/psmodel.py --b4 --strict --gdi H:\DC\netgd-images\gd_b0hello --log b4-1.log
```

- **1 回目（SWD リセット、Dreamcast はメニューの状態）**：リセットから約 1.5 s でドライブが現れる。B3 と同じ「メニューのあとに現れる」形なので、`PF b4 gdi` / `PF b4 up` が出たらパッドの **Start**。1ST_READ のあとテレビにカラーバーと「NETGD B0 BOOT OK」。ファームはそのまま応答を続ける（終わらない）。
- **2 回目（本番：電源投入）**：Dreamcast の電源を切る（GDEMU も切れる）→ 入れる。ファームはフラッシュから走る。**Start なしで自動で起動する見込み**（電源投入からドライブが約 1.5 s で見える）。起動後に `probe-rs attach @P $E | Tee-Object -FilePath b4-2.log`（RTT の最初の 4 KB は残る）。`gpbr4=` が 0 か（バックアップ領域が電源で消えるか）も見る。電源投入では GPBR5 も消える見込みなので、フォルダはビルドの既定（b4v0 = 12）。
- 逃げ道の確認（任意）：ボタンを押したまま電源投入 → `PF b4 boot ... esc=3`、ドライブなし（BIOS はディスクなしの画面）。
- 2 回続けて走らせるとき：前の回が駆動中なので GPBR4 = `B4RN` のまま → **リセットの前に必ず GPBR4 に 0 を書く**（書かなければ esc=1 で何もしない。これが正しい動き）。

## 8. テレビに出るはずのもの

| 場合 | テレビ |
|---|---|
| 正常（gd_b0hello） | セガのロゴ → ライセンス画面 → カラーバーと「NETGD B0 BOOT OK」（B3 runs 51・57 と同じ） |
| 逃げ道（印・ボタン・カードの不備） | ディスクなし（メニュー、または「ディスクを入れてください」の画面） |
| 止まり（`PF b4 stop`） | その時点で G1 が切れる：BIOS がドライブを見失う（メニューに戻る、黒い、固まる） |

## 9. だめなときの戻り

- SWD でハーネスの ELF に戻す：`probe-rs download @P --verify --binary-format elf H:\OpenGDEmu-b3\tools\pinfind\out\b3v3.elf`（sha256 bf248c2d…、B3 runs 57 で起動）。GPNVM はそのまま。b3v3 は v55s を `NETGD.BIT` から読むので、カードも v55s に戻す。
- SMC のタイミングを疑うとき：`b4v0-t2.elf`（または GPBR5 = 0xB400010C）。

## 10. 未確認・危険（書き込み前のレビュー向け）

1. **SMC で core のレジスタを読み書きし、wrapper のコマンドも SMC で出すのは初めて**（B1 は v55s のコアで slot 4 の読み書きと FIFO の押し込みを SMC で確認、コマンドはビットバン。B3 は押し込みだけ SMC）。v55p の tb は推奨値でグループの有効化・混合のアクセスを通している。
2. v55p の実機での初めての使用（ビットストリームも CI だけ）。PS の予測 658,967 は v55g / v55s と同じ規則（header − 17）。外れれば esc=7（何も駆動しない）。
3. 電源投入の 255 ms の BIOS の確認のとき、ドライブはまだない（約 1.5 s で現れる）。flycast では 10 s 以内に現れれば起動した（F0 :206）。実機で同じかは未確認。
4. DMARQ のグループを開けたままにする（B3 は約 2.8 s で切れていた）。休止中の DMARQ High は健康診断で止める。
5. 健康診断の wrapper モードへの切り替え（500 ms ごと、数 µs、コマンドの合間だけ）。B3 は 500 ms ごとにデータ相の中でも切り替えていた。
6. GPBR4 の印が電源で消えるか未確認（§3）。消えなければ、異常のあとは電源を入れ直しても逃げ続ける（ホストが 0 を書くまで）。
7. （b4v0）MIL-CD（CDI）は未対応だった。**b4v1 で対応**（§12.3）。
8. 1 回の DMA の読みの上限は B3 と同じ（最初の語 5 s、停滞 5 s、全体 0.3 s × セクタ + 10 s）。大きなゲームの長い読みでは塊（4080 語）ごとに SD を読むので、SD の遅いカードで停滞に近づく可能性。
9. ボタン（PA20）は census で動きを確認しただけ（押すと Low の極性は v5.5 からの仮定）。
10. 応答は 100 µs ごとのポーリング（B3 は 500 µs）。コアの IRQ（PA22）は使わない。
11. defmt のログはコマンドごとに 1 行。ホストが読んでいないと 4 KB を超えた分は捨てられる（起動の最初の分は残る）。

## 11. ユーザーに決めてほしいこと

| # | 内容 | 選択肢 |
|---|---|---|
| U-B4-1 | カードの `NETGD.BIT` を v55p.rbf（CI run 46223541657、82,373 B、sha256 88c19ea6…）に差し替えてよいか | 差し替える（B3 に戻すときは v55s に戻す）/ 別のファイル名で両方置く設計に変える |
| U-B4-2 | 異常の印（GPBR4）は電源を切るかホストが消すまで残す、でよいか | このまま / 1 回逃げたら消す |
| U-B4-3 | GDI がない・壊れているフォルダのとき、ドライブごと出さない（今）か、「ディスクなし」のドライブとして見せるか | 今のまま / ディスクなしで見せる（製品向き、次の段階） |
| U-B4-4 | 製品の既定フォルダ（01）。ユーザーのカードの 01 は GDmenu の CDI。b4v1 は CDI を出すので 01 でも起動の見込み（実機未確認） | b4v1-d01 で試す / 試験は 12 の ELF のまま |
| U-B4-5 | SMC の既定を v55p の推奨値にする（今）か、v55s で実機確認済みの T2 にするか | v55p（b4v0）/ T2（b4v0-t2） |

## 12. b4v1（2026-11-29）：消えない記録、SD の再初期化、CDI

b4v0 の実機（runs §42）で分かったこと：SWD のプローブ（DC から給電の Pico）の差し直しで MCU がリセットされ、RTT のログが消えた。そのリセットのあと `PF b4 sd r=1 ... err=Cmd { cmd: 8, err: ResponseTimeout }` → esc=4（カードは前の起動の転送状態のまま、電源は切れていない）。`gpbr4=0` だったので、そのリセットでは GPBR4 も消えた（プローブの差し直しの電圧低下と思われる）。コミット：3d6bb596・847ebbf2（記録）、0ff0a742（SD）、47511527（CDI）。

### 12.1 消えない起動の記録（`b4_prev.rs`、`psload::b4::P_*`）

- SRAM1 の最後の 256 B（0x20083F00〜0x20083FFF、リンカの `.b4keep`、NOLOAD）。**電源が切れないリセット（NRST・ウォッチドッグ・ソフトリセット・プローブのリセット）では残る**（はずだったが、b4v1 / b4v1a では Reset が 0 で埋めていた。残るのは b4v2 から、§12.6）。電源が切れると中身はでたらめになり、印と CRC で捨てる。
- 2 つの記録（各 32 語）：**0x20083F00 = この起動の記録**（随時更新）、**0x20083F80 = 最後の「走った」記録**（カードのマウントより先へ進んだ前の記録を起動時に写す）。駆動中のリセットのあと、次の起動は GPBR4 = `B4RN` で逃げ、その逃げの記録が前の記録を上書きするので、走った回を別に残す。
- 中身：語 0 `B4PV`、1 版（1 | 32 << 16）、2 起動の回数、3 RSTC_SR（bits 10:8：0 電源投入、2 WDT、3 ソフト、4 NRST）、4・5 起動時の GPBR4・GPBR5、6 段（1 起動、2 カード、3 PS、4 応答中）と旗（bit 8 大きな読みが完了、9 大きな読みがホストに打ち切られた = MIL-CD の NOP、10 GET_TOC、11 IP.BIN を読み終えた）、7 終わり方（esc | ab << 8 | trip << 16 | 種類 << 24：1 逃げ、2 止まり、3 panic、4 HardFault、5 trip。**0 = 走っている途中で切れた**）、8 フォルダ | CDI << 8 | トラック数 << 16、9 コマンド数、10・11・12 DMA の読み（開始・完了・セクタ）、13〜15 最初 / 最後の CD_READ の FAD と数、16 SD の誤り | ホスト側の終わり << 16、17 DC_RSTn の立ち下がり | SRST << 16、18〜21 時刻 ms（応答開始・最初の CD_READ・大きな読みの終わり・最後の書き込み）、22〜24 最初の大きな読み（FAD・数・res | 送ったセクタ << 8。大きな読み = 2 セクタ以上で IP.BIN の 16 セクタ以外 = 1ST_READ の候補）、25 最後のコマンド、26 CHECK の数、27 SD の初期化の回数 | 結果 << 8、31 CRC-32（語 0〜30）。
- 更新：コマンドごと・DMA の読みごと・健康診断ごと（500 ms）・止まるとき（panic・HardFault・trip も）。割り込みを止めて数 µs。
- 起動時のログ（最初に）：`PF b4 prev ...`（前の起動）、前が「走った」記録でなければ `PF b4 run ...`（残してある走った回）、それぞれ `w=[...]` の 32 語、`PF b4 prev new boot= rstc=`。

**SWD で読む（RTT なしで）**：

```powershell
probe-rs read @P b32 0x20083F00 64 | Tee-Object -FilePath b4-prev.txt
python tools/pinfind/psmodel.py --b4-prev --log b4-prev.txt        # 2 つの記録を解読（語をコマンド行に並べてもよい）
```

`probe-rs read` がコアを止めるか（§4 の注意と同じ）は未確認。読むのは起動して応答が落ち着いたあと、またはテレビの結果を見たあと。

### 12.2 SD の再初期化（`sdcard::init_recover`、b4 のときだけ）

`init` が失敗したら最大 5 回：HSMCI を識別モード（1 ビット、400 kHz）に戻す → CMD12・CMD7(0)（結果は見ない）→ 20 / 100 / 300 / 800 ms 待つ → 74 クロック以上を 4 回 → CMD0 → `init` を最初から。`PF b4 sd ... tries=`、記録の語 27。ほかのビルドの `init` は変えていない。

### 12.3 CDI（MIL-CD / CD-ROM）

- フォルダに `.GDI` がなく `.CDI` があれば、その最初の 1 つを使う（`.GDI` が先）。ファイルの末尾の記述子を `discimg::cdi::parse_info` でカードから読み、各トラックはその 1 つのファイルの範囲（`file_offset`、1 セクタ 2048 / 2336 / 2352、Mode 1 / Mode 2）。ファイルに収まらないトラックは拒否。
- 答え（`psload::run6h`、`discimg::atapi` の CDI の答えとバイト単位で同じことをホストテストで確認、`tests/run6h_cdi.rs`）：TOC は全トラック（領域 0 / 1 とも）、REQ_SES はセッションごと（0 = 数とリードアウト、2 = 最後のセッションの最初のトラック）、起動領域 = 最後のセッションの最初のトラック、SECNR / REQ_STAT の形式は Mode 2 のトラックがあれば 0x20（XA、E2 の D2 の形）、なければ 0x10。F2 §8.2 のとおり、0x80 以外なら BIOS は CD の道（REQ_SES 0 / 2 → CD_READ）。
- CD_READ：種類はトラックの mode と照合（Mode 2 に 0x28、Mode 1 に 0x24。違えば CHECK 5/64）。ユーザーデータの位置は 2336 なら +8、2352 Mode 2 なら +24、2352 Mode 1 なら +16。DMA の道は GDI と同じ（MIL-CD の 1ST_READ を BIOS が 32 B ずつ引いても FIFO の量が減れば進む。最後の ATA NOP で RES_HOST として終わり、NOP は GOOD）。
- 手元の CDI で解析だけ確認（データは使っていない）：`dcload-ip.cdi` 2 セッション、T1 LBA 0 / T2 LBA 11702、各 302 セクタ、2336、Mode 2、形式 0x20。`GDmenu_v0.6.cdi` T1 LBA 0（475）/ T2 LBA 11875（302）、2336、Mode 2、0x20。`NETGD_CDI=<path;path> cargo test --test run6h_cdi -- --nocapture` で表示。
- **flycast でも実機でも未確認**。BIOS の MIL-CD の 1ST_READ（32 B の DMA、行き先が飛び飛び）を v55p の FIFO と DMAC がどう流すか、NOP がデータ相の途中（BSY 中）に来たときのコアの動きは、実機で初めて見る。

### 12.4 ELF（tools/pinfind/out/、コミットしない。ソース 847ebbf2）

| ELF | 中身 | sha256 | 大きさ |
|---|---|---|---|
| `b4v1.elf` | 既定フォルダ 12（gd_b0hello、GDI）、b4v0 + §12.1・12.2 + CDI | `7ffa7e9fd253879cfe8193b1d3790ab59edc935e3b65da84fb27a8486197d018` | 1,100,424 B（フラッシュ 54,236 B） |
| `b4v1-d01.elf` | 既定フォルダ 01（GDmenu_v0.6.cdi） | `97645ef65e5c9aec4d7ed46281ea5e8e642badef02823e89027070cc721ffbcf` | 1,100,408 B |
| `b4v1-d13.elf` | 既定フォルダ 13（dcload-ip.cdi を置く新しいフォルダ） | `31b773559235154004fa9195300d0543499f64102920ec63f7d4dba64e30a5bd` | 1,100,424 B |

SRAM1：.sram1 12,548 B + .b4keep 256 B。カードの書き込みの関数はリンクされていない。

### 12.5 実行の手順（PowerShell 5.1、§7 と同じ `$P`）

1. b4v1（12、GDI）：§7 と同じ。電源投入で起動したら、**プローブを差し直さずに** `probe-rs read @P b32 0x20083F00 64` で記録を読む（RTT がなくても結果が分かる）。リセットが起きても次の起動の `PF b4 prev` / `PF b4 run` と記録 2 に残る。
2. b4v1-d01（01、GDmenu）：`probe-rs download @P --verify --binary-format elf H:\OpenGDEmu-b4\tools\pinfind\out\b4v1-d01.elf`、GPBR4 = 0、電源投入。期待：セガのロゴ → GDmenu のメニュー。記録の語 8 が `0x0002_0101`（フォルダ 1、CDI、2 トラック）、旗 bit 10・11、終わり 0。
3. b4v1-d13（dcload）：**カードにフォルダ 13 を作り `H:\DC\netgd-images\cd_dcload\dcload-ip.cdi` を写す（メインのセッションの作業）**。期待：dcload-ip の画面（IP の表示）。
4. どれも、だめなら記録を読み、`psmodel.py --b4-prev` と `--b4 --log` を見る。戻りは §9。

### 12.6 b4v2：記録が実は残っていなかった（リンカの `__ebss`）

- **原因**：`link/*.x` の `.sram1`・`.b4keep`・`.nfc`（と resident の FLASH の節）を `INSERT AFTER .bss` で入れていたため、cortex-m-rt 0.7.3 の `__ebss = .`（.bss の直後）が最後に入れた `.nfc` の終わり **0x20100000** になっていた。`Reset` は `__sbss..__ebss` を 0 で埋めるので、b4v0〜b4v1a では SRAM0 の .bss より上・SRAM0 と SRAM1 のあいだ（空き / 鏡像。バスフォールトにはならなかった）・**SRAM1 全部（0x20083F00 の記録も）** が毎回 0 になっていた。§12.1 の「リセットでは残る」は b4v1 / b4v1a では成り立っていない。b4v1a-d01.elf の `Reset` の定数：`0x20000278` / `0x20100000`。
- ついでに起動が遅かった：約 262,000 語の書き込みを 4 MHz の RC で（1 語 6〜7 サイクル）≈ 0.4 s。直したあとは 377 語（≈ 0.6 ms）。全部のビルド（既定・board-v60・resident・ps-*・b4）で同じだった。
- **直し**：4 つのリンカスクリプトとも `INSERT AFTER .uninit` に（.uninit の終わりは `__sheap = __euninit` にしか使われない）。`ASSERT(__ebss <= ORIGIN(RAM) + LENGTH(RAM))` を足したので、また外へ出たらリンクが止まる。.sram1 / .nfc の静的変数（ide `CD_READ_BUF`、cdda `RING`、b4_card `HD`・`FILES`・`WIN`・`BLK`、run6h の同じもの）は全部「使う前に書く」（`mount` が `HD`/`FILES` を入れ直す、`cdda::init` が `RING` を 0 に、lzma は `Decoder::new` で確率表を初期化）ので、0 で埋めなくても変わらない。.uninit（defmt-rtt の BUFFER）も前は 0 で埋まっていたが、MaybeUninit なので問題ない。
- 確認（readelf / nm）：b4（フォルダ 01 / 12 / 13）`.bss 0x20000278 +0x5e4`、`__ebss = 0x2000085c`、`.b4keep 0x20083f00 +0x100`、`Reset` の定数 `0x20000278` / `0x2000085c`。既定 `__ebss = 0x20002f08`、board-v60 / board-v60+resident `0x20001f08`、ps-b1 `0x200005dc`。resident の `.image_pad` は .data の LMA の直後のまま。`pinfind` 単独は既存の `use r4`（E0432）、`ps-run6h` は圧縮版の段 0 ビットストリームがないので組めない（今回の変更とは関係ない）。ホストテスト：common の全クレート、tools/pinfind（206、skip 25）とも OK。

| ELF | 中身 | sha256 | 大きさ |
|---|---|---|---|
| `b4v2.elf` | b4v1a + 本節（フォルダ 12） | `333de4e02bc7df69a91ea08272ac8ade99ff21b5a50e61bd049a365694e9c40b` | 1,100,392 B（text 53,604 B） |
| `b4v2-d01.elf` | 同（フォルダ 01、GDmenu） | `99273e18b6304732b1bb5bfab2772d1f0e925c87408916e2ad9e59fe9e31c45f` | 1,100,376 B（text 53,600 B） |

実機で見ること：電源を切らずにリセット（NRST / プローブ）したあと、`PF b4 prev` が前の起動の記録を出す（b4v1a までは毎回「記録なし」だったはず）。

### 12.7 b4v4（2026-11-29）：静止・フラッシュの記録・ウォームブートの nCONFIG・LED（`ag16k-b4-alternatives.md` の B-1・A-1・A-3・C-1・A-8）

- **B-1（ホストテスト、`run6h_cdi.rs` の `real_cdi_when_present`）**：手元の `dcload-ip.cdi`・`GDmenu_v0.6.cdi` で、`locate` + `file_offset`（`b4_card::read_sector` と同じ位置）から読むと、REQ_SES 2 の FAD（11852 / 12025）の先頭が `SEGA SEGAKATANA`、+16 が PVD `CD001`、ルートは FAD 178（セッション 1）、`1ST_READ.BIN` は **セッション 1 のトラック 1**（Mode 2）の FAD 181〜192（12）/ 181〜472（292）。どちらも 1 回の CD_READ 0x28 の DMA で読める。**答え（TOC / REQ_SES / SECNR / locate / +8）に誤りは見つからなかった**（直しなし）。
- **A-1 静止**：応答中にボタン（PA20、起動時の「押していない」レベルと逆が 10 ms × 5 回）→ ab=17 で普通の止め方（R14 を最初に放す → バス・FPGA・SD を止める → GPBR4 = `B4FL`）→ WFI。RTT と記録 0x20083F00 はそのまま。`PF b4 quiesce btn`。ビルドの `NETGD_B4_AUTOQ_S=N` で「N 秒 CD_READ がない」→ ab=18（既定なし）。極性は `PF b4 boot ... btn_idle=`。GPBR4 = B4FL なので、Pico をつないだときにリセットされても次の起動は逃げる（記録は残る）。
- **A-3 フラッシュの記録（ユーザーの OK 2026-11-29）**：最後のページ **0x0009FF00〜0x0009FFFF（ページ 511）**。語 0〜31 = この起動の記録（`P_*`）、32 `B4FS`、33 版、34 seq（書いた回数の通し）、35 理由（1 逃げ・2 止まり・3 静止・4 自動の静止 | esc << 8 | ab << 16 | この起動の何回目 << 24）、36 ms、37〜40 C-1 の PIOA / PIOB（前・後）、41 ボタン、42 GPBR4、63 CRC-32。EEFC0 の EWP（ページの消去 + 書き込み）だけ、SRAM の関数から割り込みを止めて。書くのは試行の終わり（止まり・静止・カードの段より後の逃げ）だけ、1 回の起動で 3 回まで。印・ボタンの逃げでは書かない（読み出しの道）。panic / HardFault / SysTick の trip では書かない。像（59.4 KB、終わり 0x8E82C）がページに届く・ページが空でも B4 の記録でもないときは書かない。
  - 読み方：**ボタンを押したまま電源を入れる**（逃げ (b)、何も駆動しない・書かない）→ `probe-rs read @P b32 0x9FF00 64` → `python tools/pinfind/psmodel.py --b4-prev <出力>`（`B4FS` を見て記録 + 後ろの語を解読）。
- **C-1**：起動時に CONF_DONE が High なら、逃げの判定のあと SD より先に nCONFIG を Low、100 ms 待つ。前後の PA1・PA3〜8・CONF_DONE・nSTATUS を `PF b4 c1` とフラッシュの記録に。
- **A-8 LED**：PB18（v5.5 の赤 LED。sweep 11 T1 で FPGA のどのボールにもつながらない、SD の線でもない）。起動で 3 回、逃げで esc の数を 3 s ごと、静止で 1 Hz、止まりで 5 Hz（SysTick で駆動、パターンの間だけプッシュプル）。6.0 の LED が PB18 かは未確認（光らなければ別のピン）。
- NOP：`NETGD_B4_NOP=good|abrt`（なし = GOOD、今まで通り）。flycast の結果待ち。
- A-7（SD のログファイル）はこの回は入れていない。

| ELF | 中身 | sha256 | 大きさ |
|---|---|---|---|
| `b4v4-d01.elf` | フォルダ 01（GDmenu の CDI）、`NETGD_B4_AUTOQ_S=20`、NOP GOOD | `a8675d3fd86f08650d6026fddb58f1f691034fcb18c1a44774a91b2b739412ea` | 1,174,644 B（フラッシュ 59,436 B） |
| `b4v4.elf` | フォルダ 12（gd_b0hello）、自動の静止なし、NOP GOOD | `9734a6d5ca93f33ddacbff1c86a61556649dec5b2502dcd16706d3b63779eff5` | 1,174,060 B（フラッシュ 59,396 B） |

ソース 811d54ec。`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=20 DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4`。

次の実機（b4v4-d01、Sonnet のレビューのあと）：Pico の USB を抜いたまま電源投入 → テレビと LED（3 回点滅）を見る → ボタンで静止（LED 1 Hz、または最後の CD_READ から 20 s で自動）→ Pico の USB をつなぐ → `probe-rs attach`（RTT）と `probe-rs read @P b32 0x20083F00 64`、`probe-rs read @P b32 0x9FF00 64` → `psmodel.py --b4-prev`。Pico がつながらない・リセットされたら、電源を切ってボタンを押したまま入れ直し、フラッシュの記録を読む。

## 13. B5：GDmenu のメニュー（`0x52`）、NOP は円盤の種類ごと、自動静止（2026-11-30）

### 13.1 GDmenu が送るもの（flycast で追跡、`H:\DC\netgd-flycast` の fctrace9 = `GDEMU52=1 GDEMU_DIR=<NN フォルダ>`）

- 1ST_READ のあと KOS の初期化の組（00 / 11 / 70 / 71 / 13 / 14）、**`52 00`**（データ 8 バイト：ブートローダーの語・ファームの語、各 `BCD(主) << 24 | BCD(副) << 16 | BCD(修正) << 8` のリトルエンディアン）。
  - 答えない（CHECK 5/20/00）・**5.12.0**：「GDEMU FIRMWARE UPDATE 5.13.0 OR HIGHER IS REQUIRED」→ 本体メニューへ（実機 64 のテレビと同じ）。**5.13.0 で通る**（flycast で 3 通り確認）。REQ_MODE の "Rev 5.00" は関係なかった（変えていない）。
- `/cd/list.ini` を自分の円盤で探す（ユーザーの GDmenu_v0.6.cdi には無い）→ 無ければ **`52 81 55`（次）を繰り返して各フォルダの IP.BIN（GD は FAD 45150 / CD は最後のセッション）を読み、01 に戻ったら止める** → `52 82 01`。毎回 KOS の cdrom_reinit（00 / 11 / 70 / 71 / 13 / 14）が続く。
- カーソルを動かすと **`52 82 NN`**（その円盤の IP.BIN 周りを読む）。A で同じ `52 82 NN` と再初期化。**そのあと flycast では BIOS の再起動が起きなかった**（GDmenu の中で回り続ける。原因不明、実機で見る）。

### 13.2 b4 の実装（`VH_GDEMU` = 変数語の bit 13、B5 だけ）

- `psload::run6h`：`52 00` = 8 バイト（ブート 0.0.0、ファーム **5.20.0** = 主ファーム ide.rs の `GDEMU_COMPAT_VERSION` と同じ、長さ 0 = 全部）。`52 82 n` / `52 81 55|44` = `HAct::Gdemu`。他の副コマンドは CHECK 5/24/00。`gd_target`：番号のフォルダに `.GDI` / `.CDI` があればそれ（0 = 起動のフォルダ）、無ければ拒否（ディスクはそのまま；ide.rs の「無い番号は 01」は真似ていない）。次 / 前は 1〜99 で巡回、画像のあるフォルダだけ。
- `b4_card::remount`：窓とエクステントを捨て、`gdi()` で読み直す（SD は読むだけ）。失敗したら元のフォルダを読み直して CHECK 5/24/00。`b4_srv::gdemu_switch`：同じフォルダなら何もせず GOOD、違えば読み直し → 変数語（NOP）と `drv_new`（新しい円盤の形式・STANDBY・センス無し）→ GOOD（SECNR は完了の書き込みで新しい円盤のもの）。ホストは BSY のまま待つ（ide.rs と同じ順）。トレイの窓（0x06 → BUSY）・UNIT ATTENTION は入れていない。
- そのあとの SRST / DC_RSTn / BIOS の再初期化は今まで通り（選んだ円盤のまま。DC のリセットで 01 に戻すのは未実装）。
- 記録：`PF b4 gd cmd= cur= to= ok= ms= cdi= nt= var= secnr=`、`P_GD`（語 28：今のフォルダ | 切替回数 << 8 | 拒否 << 20）。

### 13.3 NOP・自動静止・ab=5

- `NETGD_B4_NOP=auto|good|abrt`（**既定 auto**）：CDI は ABRT、GDI は GOOD（`psload::b4::nop_abrt_for`；GPBR5 の `HOST_NOP_ABRT` は常に ABRT）。切替のたびに円盤に合わせ直す。
- `NETGD_B4_AUTOQ_S`：0（なし、製品）か **90 以上**（ビルドで拒否）。`0x52` も「読み」と同じく時計を戻す。
- 実機 64 の ab=5（90.4 s）：静止の道ではない（静止は ab 17 / 18 をそのまま返し、記録も先に書く）。1ST_READ の終わり（49.6 s）から 41 s 後で、自動静止の 90 s（最後の読みから）とも合わない。ab=5 はモード切替の読み返しだけでなく **`crd` / `wrd` / `wlive` の「2 回続けて一致しない」も同じ番号**だったので場所は分からない。B5：一致の試行を 5 → 17 回、モード切替を 3 回までやり直し、止まったら `P_MODEERR`（語 29：場所 | スロット << 8 | 最後の値 << 16）に残す。psmodel `--b4-prev` が読む。

### 13.4 ELF（tools/pinfind/out/、コミットしない）

| ELF | 中身 | sha256 | 大きさ |
|---|---|---|---|
| `b5v0-d01.elf` | フォルダ 01、自動静止なし、NOP auto、`0x52` | `29063160435593653d0d60197470a46abc301be60b60202713eb9b390d185aca` | 1,194,112 B（text 61,328 B） |
| `b5v0-d01q.elf` | 同、自動静止 180 s（診断用） | `cd7ff29c1ae3d47a056339edf9565430f1e701b95bc46d38514badab3e8398ba` | 1,194,816 B |

`NETGD_B4_DIR=01 DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4`（q は `NETGD_B4_AUTOQ_S=180` を足す）。同じ入力で同じバイト列（確認済み）。

### 13.5 ユーザーに決めてほしいこと

| # | 内容 | 案 |
|---|---|---|
| U-B5-1 | `52 00` が GDEMU のファーム版（5.20.0）を名乗る（GDmenu は 5.13.0 以上を要求、名前の欄は無い） | 5.20.0（主ファームと同じ）/ 5.13.0（最低） |
| U-B5-2 | DC のリセットボタンで 01（メニュー）に戻すか、選んだ円盤のままか | 今はそのまま |
| U-B5-3 | 切替のときトレイの窓（OPEN → BUSY、UNIT ATTENTION）を真似るか（flycast の GDmenu は無しで動いた） | 実機で起動しなければ入れる |
