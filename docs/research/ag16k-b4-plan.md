# B4：製品の形のファームで、電源投入から SD の GDI を起動する（feature `b4`）

2026-11-29、Opus。`ag16k-boot-plan.md` §6 B4 の実装と手順。**実機では未実行。**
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
7. MIL-CD（CDI）は未対応。`.GDI` がなく `.CDI` だけのフォルダ（ユーザーのカードの 01・02）は esc=9 で何も駆動しない（`PF b4 gdi r=2 ... cdi=true`）。次の段階：TOC（CD の単密度、2336 / 2352）、SECNR の CD 形式、Mode 2 Form 1 の読み、BIOS の 32 B の DMA と NOP での打ち切り（boot plan §4）。既存の `cdi.rs` は embedded-sdmmc 経由で、B4 の FAT の道とは別なので、この段では入れなかった。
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
| U-B4-4 | 製品の既定フォルダ（01）。ユーザーのカードの 01 は GDmenu の CDI なので、MIL-CD 対応まで B4 は 01 では起動しない | 試験は 12 の ELF で / 01 に GDI を置く |
| U-B4-5 | SMC の既定を v55p の推奨値にする（今）か、v55s で実機確認済みの T2 にするか | v55p（b4v0）/ T2（b4v0-t2） |
