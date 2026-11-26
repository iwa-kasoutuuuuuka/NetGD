# AG16K PS 構成：EP2C5 stage-0 は user mode に入るか（ps-sweep9、2026-11-26）

前回 (ps-sweep8) の計画は `ag16k-ps-plan-sweep8.md`、結果は `ag16k-ps-runs-20261124.md` §15。今回は Fable の「Run 1」をそのまま実装したもの。実機では未実施。

## 1. 確かめたいこと

sweep8 で全入力の EP2C5F256C8 stage-0 (`stage0.rbf`) を全量送り、CONF_DONE (PB1) が clk 386,719 で上がった。これは末尾の FF の列 (48,295 バイト目から) に 359 クロック入った所で、データは 386,736 クロックあるので、最後の 17 クロックは送っていない。user mode に入ったかは分からない。

今回は状態線 (PB1/PB2) ではなく、FPGA の I/O につながっているはずの MCU のピンに聞く。

- 未構成・構成中の FPGA の I/O には弱いプルアップが入っている (想定)。MCU のプルアップを切って一瞬 Low に引いて放すと、数 µs で High に戻るはず。
- stage-0 は全ピン入力でプルアップなし。user mode に入っていれば、放した線は 1 ms 以上 Low のまま残るはず (浮いた線の電荷)。
- どのフェーズ (M_C0・M_C1・M_C2) で「Low のまま」に変わるかで、初期化の仕方 (追加クロックが要るか) が分かる。
- stage0.rbf は sweep8 と同じファイル：48,342 バイト、sha256 `ad0325fa25c1c040bb5f464e5d42aebbc2983cdd4f711988bf72077ec461c775`、POSIX cksum 1021383474。指示の `out-ci\run4\stage0-ep2c5-rbf\stage0.rbf` は run2・run3 と同じ sha256 だった。build.rs の既定は sweep8 と同じ run3 のパスのまま。どれを指定しても build.rs が長さ・sha256・cksum で同じファイルに固定する。リポジトリには入れない。

## 2. 方式

- 電源 1 回。ゲートの 2 試験のあと、ゲートを通ったときだけ測定付きの全量ロードを **1 回** (再試行なし)。ゲートを通らなければ、そのあとは何もしない (測定もしない)。
- ゲート (`psload::sweep9::ATTEMPTS`)：sweep8 の #0 と #2 をそのまま番号 0・1 にしたもの。コンパイル時に sweep8 の表と全項目が同じであることを確かめている。
  - #0：AG16K stage-0 の 1024 B (対照)。582 で落ちる。
  - #1：stage0[0..2304) + 0x603 bit 0 を反転。12707 で落ちる。
  - どちらも r=0 で clk が **完全に一致** しなければゲートを閉じる。CONF_DONE ガードは sweep8 と同じ。
- 全量ロードは `psload::sweep9::full_load`。順番は次のとおり。
  1. **M_U**：nCONFIG を Low に保ったまま (sweep の終わりの状態で、念のためもう一度 Low にする) 測る。
  2. sweep8 と同じ開始処理 (再アーム、守られたハンドシェイク、CONF_DONE low、DATA0/DCLK が high、出力にする)。ストリームを送り、DCLK の立ち上がりごとに PB1 と PB2 を同じ PDSR の読みで見る。CONF_DONE が high になったらその標本で止める。データが尽きたら DATA=1 を最大 64 クロック。sweep8 と同じ規則。
  3. DCLK/DATA0 を入力に戻してから **M_C0** を測る。
  4. 出力に戻し、止めたバイトの残りのビットとファイルの残りのバイトを **本当のデータで** 送る (48,342 バイト目まで。sweep8 どおりなら 17 クロック)。クロックごとに nSTATUS を見て、Low なら止める。CONF_DONE はここでは停止条件にしない。入力に戻し、**M_C1** を測る。
  5. 出力に戻し、DATA=1 を 512 クロック送る (nSTATUS は同様に見る)。入力に戻し、**M_C2** を測る。
  6. nCONFIG を Low にし、sweep8 と同じ post 標本 (0・1・11・111 ms) を取ってから **M_U2** を測る。
- nCONFIG を解放しているのは、ロードの開始から M_C2 の終わりまでだけ。CONF_DONE から nCONFIG Low までの時間 (hold) は 2 重に制限する。
  - psload が「測定にかかった時間 (ファームが DWT で測って返す) + クロック数 × 4 µs」で数え、900 ms を超えそうな段は始めない (`HOLD_CAP_US`)。
  - ファームの SysTick フックが M_C0 の開始から 1,000 ms で nCONFIG を Low にして run を終える (`m9::HOLD_DEADLINE`、`HOLD_HARD_MS`)。
  - 予定ではフェーズ 1 回が約 35 ms なので、hold は約 110 ms になる。
- ログは測定中には書かない。結果は RAM に置き (`m9::RES`・`m9::PH`)、nCONFIG を Low にしたあとでまとめて出す。
- 安全の枠は sweep8 と同じ。PFGO のアーム語 (116159e2 の論理のまま)。precheck の直後、何も駆動する前に PFRN に書き換える。30 s の制限。PA23/PA24 は sweep8 と同じ使い方、PA25 はシンクのみ。終了時は nCONFIG Low。
- ビルドは次のとおり (mcu/netgd)。
  - `DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-sweep9`
  - `ps-sweep9` は `ps-sweep8` を含む。RTT バッファが 4096 未満なら build.rs が止める (`sweep9_rtt`)。
  - ELF は `tools/pinfind/out/netgd-pinfind-sweep9-f377fe36.elf`。

## 3. 測定 M (`pinfind.rs` の `m9`)

候補の線を表の順に 1 本ずつ測る。

1. 駆動前の値を読む (ブート時のままのプルアップ。`f` のビット 3)。
2. ここから PRIMASK を立てる。`CODR` (ラッチ 0。まだ入力)、`MDER` (オープンドレイン)、`PUDR` (MCU のプルアップを切る) の順に書く。
3. `OER` で Low に引く。ラッチ 0 のオープンドレインなので、High には決して駆動しない。
4. `OER` から 0.5 µs 後から 1.5 µs まで、PDSR を読み続ける。1 回でも High なら**衝突**とする。すぐ `ODR` で放し、元に戻し、その線は以後のフェーズでも駆動しない。
5. 1.5 µs で `ODR` (入力に戻す)。
6. 放した時点からの DWT CYCCNT で、0.2・1・5・20・100・1000 µs の時点の値と、最初に High を読んだ時刻を取る。ループの中に除算や関数呼び出しはない (逆アセンブルで確認)。20 µs の読みのあとで割り込みを戻す。それ以降は読むだけ。
7. ブート時に取った PUSR/MDSR/OSR/ODSR に戻し (`restore`)、読み戻して照合する (違えば `f` のビット 5)。
8. 次の線まで 50 µs あける。

時間の取り方：

- MCK 96 MHz の DWT CYCCNT を使う。計算上は 0.2 µs = 19 サイクル、1.5 µs = 144、1 ms = 96,000。
- 各読みは、その時刻を過ぎた最初のループ周回で取る。遅れの最大値をフェーズごとに `late=` (サイクル) として出す。
- 0.2 µs の読みは、`ODR` のあとのレジスタの準備とループ 1 周の分だけ遅れる。実際の時刻は `late` で確かめる。
- 各フェーズの最初に、カウンタが進むことを確かめる。止まっていれば駆動しない (`dead=true`)。
- ループには回数の上限もある (駆動 48 回、監視 400,000 回)。

触ってよい線：

- ブート時 (main.rs の `prepare_pins` のあと、`main_sweep3` の先頭 `m9::capture_boot`) に PIO 入力 (PSR=1、OSR=0、MDSR=0) だった候補だけ (`TOUCH`)。
- それ以外の候補は測らない (`f` のビット 2)。
- 戻すときは、出力も multi-drive も有効にしない。

## 4. 候補の線 (`psload::sweep9::CANDIDATES`)

指示の v5.5 の 33 本を、リポジトリの定義と突き合わせた。違いはなかった。

- SMC：`mcu/embassy-atsam3/src/smc.rs` のコメントとマスク。D0〜D7 = PB9〜PB16、D8〜D14 = PB25〜PB31、D15 = PB6、A0/NBS0 = PB7、A1 = PB8、A2〜A8 = PC0〜PC6、NRD = PB19、NWE = PB23、NCS3 = PC17、NBS1 = PC15。`tools/pinfind/pins2asf.py` の `MCU_MAP` とも一致する。
- IRQn = PA22 (`embassy-atsam3/src/lib.rs` の `mcu_irqn`、ide.rs)。
- RSTn = PA30 (`docs/PCB.md` の "Logic Reset"、pins2asf。6.0 では仮定)。
- 48 MHz = PA21 (ファームの PCK0) と PA28 (`docs/PCB.md` の PWMH0)。どちらが本物かは未確定 (`g1-ag16k-port.md` §2-4、LOG)。両方とも測る。
- census (`gdemu60-status-20261123.md`) では 96 本中 94 本が high (プルアップを切っても high) で、候補の 33 本はすべてその中に入る。食い違いはない。

| i | 線 | 信号 | i | 線 | 信号 | i | 線 | 信号 |
|---|---|---|---|---|---|---|---|---|
| 0 | PB9 | D0 | 11 | PB28 | D11 | 22 | PC4 | A6 |
| 1 | PB10 | D1 | 12 | PB29 | D12 | 23 | PC5 | A7 |
| 2 | PB11 | D2 | 13 | PB30 | D13 | 24 | PC6 | A8 |
| 3 | PB12 | D3 | 14 | PB31 | D14 | 25 | PB19 | NRD |
| 4 | PB13 | D4 | 15 | PB6 | D15 | 26 | PB23 | NWE |
| 5 | PB14 | D5 | 16 | PB7 | A0/NBS0 | 27 | PC17 | NCS3 |
| 6 | PB15 | D6 | 17 | PB8 | A1 | 28 | PC15 | NBS1 |
| 7 | PB16 | D7 | 18 | PC0 | A2 | 29 | PA22 | IRQn |
| 8 | PB25 | D8 | 19 | PC1 | A3 | 30 | PA30 | RSTn |
| 9 | PB26 | D9 | 20 | PC2 | A4 | 31 | PA21 | CLK48 (PCK0) |
| 10 | PB27 | D10 | 21 | PC3 | A5 | 32 | PA28 | CLK48 (PWMH0) |

触らない線 (`FORBIDDEN`)：

- PA0、PA1、PA3〜PA8、PA11、PA12、PA20、PB18。
- PS の PA23・PA24・PA25・PB1・PB2 (既存の役割でだけ動かす)。
- 念のため PA2 も加えた。

これらが候補に入っていないことは 3 か所で確かめている。

- psload のコンパイル時検査 (重複、禁止の線、マスクの重なり、33 本)。
- pinfind.rs `m9` のマスク検査 (PS の 5 本、PA 側の禁止マスク 0x001019FB、PB18)。
- ホストテスト。

## 5. 予測 (`python tools/pinfind/psmodel.py --sweep 9`)

| 線の種類 | M_U | M_C0 / M_C1 / M_C2 | M_U2 |
|---|---|---|---|
| FPGA の user I/O、user mode に入った | 速く戻る (20 µs で high) | user mode に入ったフェーズから 1 ms でも low | 速く戻る |
| FPGA の user I/O、user mode に入らない | 速く戻る | 速く戻る | 速く戻る |
| FPGA のプルアップがない (FPGA につながっていない、専用クロック入力など) | 遅い | 遅い | 遅い |
| 何かが駆動している | 衝突 (以後は測らない) | — | — |

初期化の仕方は、user mode と判定された線が最初に 1 ms low を保ったフェーズで分ける。

- M_C0：CONF_DONE の時点ですでに user mode。追加クロックは要らない。
- M_C1：ファイルの最後の 17 クロック (FF の列の残り) で user mode に入る。
- M_C2：さらに DATA=1 の追加クロック (≤512) が要る。

ゲートの予測は sweep8 と同じで、psmodel で計算し直した。

| # | 内容 | モデル | 予測 |
|---|---|---|---|
| 0 | AG16K stage-0 1024 B | dec | 582 |
| 1 | stage0 2,304 B + rbf[0x603]^=0x01 | crc | 12707 |

## 6. ログ (`PF s9 ...`)

```text
PF s9 hdr rc=2379527099 cc=1464191408 n=3 cut=2304 ns=<推定> sc=1021383474 sl=48342 d6=false
PF s9 pins n=33 p=[41, 42, ...] touch=[A, B, C] psr=[..] osr=[..] mdsr=[..] pusr=[..] odsr=[..]
PF s9 mcfg mhz=96 drive=144 settle=48 cp=[19, 96, 480, 1920, 9600, 96000] gap=4800 unmask_cp=3 hold_cap_us=900000 hold_hard_ms=1000 extra=512
PF armed ... / PF precheck passed ... / PF waiting 10 s ...
PF s9 a=0 r=0 clk=582 ...            (sweep8 の a= 行と同じ形式)
PF s9 a=1 r=0 clk=12707 ...
PF s9 gate ctl= pick=<2|255> full=<1|0|3> left_ms= fail= need_ms=
PF s9 full r= clk= bytes= pad= stop= rest= rc= extra= xc= hold_us= tripped= htrip= ms= ran= lines=[5] at=[5] post=[4]
PF s9 ph=<0..4> pdsr=[A, B, C] us= n= late= drive= dead=      (測ったフェーズごと)
PF s9 m ph=<0..4> i=<0..32> f= lv= up=                          (フェーズ x 線)
PF s9 end Done ms= tripped= ncfg_low= cdtrip= full= restored=
```

各行の項目：

- `pins`：`p` は線の番号 (port x 32 + bit、表の順)。`touch` などは候補のマスクを付けたブート時のレジスタ (10 進)。
- `full`：
  - `r` は CONF_DONE までの結果 (sweep8 の FR_*。1 = CONF_DONE)。
  - `bytes` は止めた時点で送り終えたバイト数。止めたバイトの最後のビットまで送っていれば、そのバイトも数える。
  - `rest`/`rc` はファイルの残り。`extra`/`xc` は追加クロック。rc/xc の値は 0 未実施、1 完了、2 nSTATUS low、3 出力拒否、4 デコード失敗、5 短い、6 hold の上限、7 デッドライン。
  - `hold_us` は CONF_DONE から nCONFIG Low までを数えた値。`htrip` は SysTick の hold 上限が働いたか。
  - `ran` は測ったフェーズのビット。`lines` は各フェーズ直前の PB2/PB1 (ビット 0 nSTATUS、ビット 1 CONF_DONE、255 = 未実施)。`at` は各 C フェーズ開始時の hold の値。
- `ph`：`pdsr` は測る前の PIOA/B/C の PDSR の生の値。`n` は駆動した本数。`late` と `drive` は最大値 (サイクル)。
- `m`：
  - `f` のビット：0 衝突、1 以前の衝突で飛ばした、2 ブート時に PIO 入力でなく飛ばした、3 駆動前に high、4 トリップやカウンタ停止で飛ばした、5 戻した後の照合が不一致、6 監視ループが回数上限で終わった。
  - `lv` のビット k は、0.2/1/5/20/100/1000 µs の k 番目の読み。
  - `up` は最初に high を読んだ時刻 (100 ns 単位。65535 = 1 ms 以内に読まなかった)。
- 衝突があれば `PF s9 collisions [A, B, C]` も出る。ゲートで止まったら `PF s9 full skipped: gate= sweep_done= tripped= (...)` と、`gate miss` の行が出る。

RTT の量：

- m 行は 1 行最大約 10 バイトで、165 行で約 1.7 KB。ほかの行を合わせて最悪でも約 2.9 KB。
- 実行のあとにまとめて書くので、ホストが読んでいなくても入るように 4 KB にした (build.rs が強制する)。
- RAM は .data 756 + .bss 404 + .uninit 4,096。

## 7. 判定 (`psmodel --sweep 9 --log run.txt`)

- **fast** は 20 µs の読みが high、**held** は 1 ms の読みが low (どちらも駆動したときだけ)。
- 線ごとの判定：
  - **collision**：どれかのフェーズで衝突した。
  - **not-fpga-or-clock**：M_U か M_U2 で fast でない。
  - **fpga-io+usermode**：M_U・M_U2 で fast、かつ M_C0〜M_C2 のどれかで held。最初に held になったフェーズを初期化の仕方として出す。
  - **no-usermode**：M_U・M_U2 で fast、M_C でどこも held でない。20 µs〜1 ms の間に戻った C フェーズがあれば、注記に出す。
- 終了コードは 1 (異常) になる条件：
  - ゲートが予測と違う (試験の行から計算し直した値)。
  - ファームの gate 行の `fail` が計算し直した値と違う。
  - full が skipped。
  - pins 行・full 行・end 行のどれかがない。
  - ファームの線の表が sweep9.rs と違う。
  - M_U か M_U2 を測っていない。
  - 測ったフェーズに ph 行がない、または m 行が 33 本そろっていない。
  - 測っていないフェーズの m 行がある、または m 行が重複している。
- 戻した後の照合が不一致の線があれば、警告として出す。

## 8. 安全と戻す経路

- 駆動するのは候補の線だけで、オープンドレインの Low を約 1.5 µs だけ。High には決して駆動しない。駆動中に High を読んだら、すぐ放す。
- `fpga_off` (pinfind.rs) は最初に `m9::release_all` を呼び、触った候補をすべてブート時の状態に戻す (`ODR` が先、次にラッチ・multi-drive・プルアップ)。
  - `fpga_off` は SysTick のデッドライン (`on_tick`)、hold の上限 (`m9::on_tick`)、CONF_DONE ガード (`confdone_trip`)、panic、HardFault、`halt`、sweep の終わりのループのすべてから呼ばれる。
  - `capture_boot` の前は TOUCH = 0 なので何もしない。
- 駆動中は PRIMASK を立てているので、フックが割り込むことはない。監視中 (20 µs 以降) にフックが戻しても、読むだけなので安全。そのあと TRIPPED が立ち、以後の線は駆動しない。
- 測定はアーム語が消費された run の中でだけ動く (`RUN_ARMED` を見る。ゲートの試験の前に必要なので、実際には必ず消費済み)。

## 9. 道具

- `common/psload/src/sweep9.rs`：ゲート (sweep8 #0・#2 との一致をコンパイル時に検査)、候補と禁止の線 (コンパイル時検査)、測定の定数、`PinRes` と `MF_*`、`full_load` (5 フェーズ、hold の勘定)、`Report9`、`RS_*`、時間の見積もり (`BUDGET_MS` ≤ 15 s)。
  - `sweep8.rs` は `start` と `FullReport::new` を crate 内に公開しただけ (動作は変えていない)。
- `common/psload/tests/sweep9.rs`：
  - 表と候補の線。
  - ゲート (どの外れ方でもそのビットだけ立つ)。
  - 模型での全量ロード：5 フェーズの順と nCONFIG の状態、測定中は DCLK/DATA0 が入力、送ったビットがファイル全体 + 1 が 512 個であること。CONF_DONE をバイトの途中・バイトの終わり・パディング中に上げる場合。
  - CONF_DONE が上がらない場合、nSTATUS が残りや追加クロックの途中で落ちる場合、各フェーズでのトリップ、hold の上限。
- `mcu/netgd`：
  - `ps-sweep9` (Cargo.toml)。
  - build.rs `sweep9_rtt`。
  - pinfind.rs：`m9`、`sweep3::full9`、`gate8` と log3 の `PF s9` 行、hdr、end、`fpga_off`、`on_tick`。
  - sweep8 のビルドは表もコードも変わらない。再ビルドの .text は sweep8a より 28 バイト小さくなった (gate8 の行の組み立てをまとめたため)。
- `tools/pinfind/psmodel.py --sweep 9 [--log run.txt]`：`parse_pins9`、`gate9`、`parse_log9`、`classify9`、`check9`、`main_sweep9`。
- `tools/pinfind/tests/test_psmodel.py` `Sweep9`：表、線、合成ログでの分類と終了コード。

## 10. 手順 (runs doc §2.2 の PFGO 方式)

PowerShell 5.1 で、1 行ずつ実行する。

```powershell
$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'
$E = 'H:\OpenGDEmu-stage0\tools\pinfind\out\netgd-pinfind-sweep9-f377fe36.elf'
probe-rs download @P --verify --binary-format elf $E                                   # 1
# 2: DC の電源を切り、Pico を抜いて 60 s 以上待つ。DC の電源を入れ、Pico をつなぐ
probe-rs read @P b32 0x400e0740 1; probe-rs read @P b32 0x400E129C 1                   # 3: CHIPID、GPBR3 (0 を期待)
probe-rs write @P b32 0x400E129C 0x4F474650; if ($?) { probe-rs reset @P }             # 4
probe-rs attach @P $E | Tee-Object -FilePath sweep9-run.log                            # 5 (end の行まで読んだら Ctrl-C)
probe-rs download @P --verify --binary-format elf H:\PicoSWD\census\netgd-census.elf    # 6
probe-rs read @P b32 0x400E129C 1                                                      # 7: 4e524650 を期待
python H:\OpenGDEmu-stage0\tools\pinfind\psmodel.py --sweep 9 --log sweep9-run.log     # 8
```

run は、10 s 待ってから約 4 s で終わる (ゲート約 0.3 s、全量約 1.2 s、測定 5 回で約 0.2 s、post 0.1 s、ログ)。

## 11. 不確かな点

- FPGA の弱いプルアップの強さ・有無は AG16K について未確認。20 µs を「速い」の閾値にした。もっと弱くて 20 µs〜1 ms で戻るなら、psmodel は no-usermode / not-fpga-or-clock の注記に出す。判定の閾値は生の `lv`・`up` から引き直せる。
- user mode のときの「浮いた線の電荷が 1 ms 保つ」は想定。漏れ電流や基板上の別のプルアップで早く戻ると、user mode に入っても no-usermode に見える。M_U/M_U2 との差 (`up` の値) も見る。
- PA21/PA28 が FPGA の専用クロック入力なら、プルアップの有無は I/O と違う可能性がある。PA28 に外部の発振器がつながっていれば衝突として出る (最大 1.5 µs の Low 引き)。
- SMC の線が FPGA 以外 (バッファなど) を通っていると、その先の挙動を測ることになる。
- CONF_DONE が sweep8 と違う位置で上がった場合も、規則は同じ (その標本で止めて、残りを送る)。CONF_DONE がパディング中に上がったら、M_C1 の前に送るものはない。
- 残りの 17 クロック (と追加の 512) を送る間に CONF_DONE が下がるなどの変化は、各フェーズ直前の `lines` と `ph` 行の `pdsr` でしか見えない。
- 測定中、各線は最大約 22 µs の間、割り込みを止める。SysTick は遅れるだけで、失われない。
- ファームの接続部分 (`m9`、`full9`) にホストテストはない。`cargo check`/ビルド、逆アセンブル (駆動窓に呼び出しなし、OER→ODR の順)、psload の模型テストで確かめただけ。

## 12. sweep9b: 実機 2 回の `dead=true` の原因と修正 (2026-11-27)

sweep9 を実機で 2 回実行し、5 フェーズすべてが `dead=true`・`n=0` だった (どの線も駆動していない。安全側の結果)。
試行行の `us`/`w`/`pw` も 0 だった。ログは `H:\PicoSWD\census\sweep9_20261127.log` と `..._20261127b.log` (同一内容)。

- 原因: ファームは DWT の CYCCNT を起動直後に 1 回だけ有効にしていた (`diag::calibrate`、sweep9 ELF の 0x809f6: DEMCR |= TRCENA、DWT_CTRL |= CYCCNTENA。ほかに DEMCR を書く箇所はない)。
  手順 4 の `probe-rs reset` は SYSRESETREQ の後でセッションを閉じ、probe-rs 0.32 の `Session::drop` → `debug_core_stop` が **DEMCR = 0** を書く
  (`probe-rs-0.32.0/src/architecture/arm/sequences.rs:909`、`session.rs:1066`)。SWD 100 kHz ではこの書き込みはファームの起動より後になる。
  TRCENA が 0 になると CYCCNT は止まり、DWT の読み値も意味を失う (実行後の SWD 読みで DEMCR = 0、DWT_CTRL = 0xb95788ad)。
  SYSRESETREQ は DEMCR も DWT も初期化しないので、ファームが再び有効にするまで止まったまま。
- 根拠: hdr 行の `ns=2270` は calibrate の時点で CYCCNT が進んでいたことを示す (止まっていれば 145)。10 s 待った後の試行行で `us=0`、各フェーズの `dead=true`。
  sweep8 (電源投入直後、probe-rs を使わずに開始) は同じコードで `us=1835` など。sweep8 と sweep9 の cfg の差 (cae49abe..8a8c4ab7、116159e2) で
  calibrate や初期化が飛ばされた箇所はない。PFGO 方式 (116159e2) で開始が電源投入から `probe-rs reset` に変わったことが差になった。
- 修正 (`mcu/netgd/src/pinfind.rs` `tb`、`psload::sweep9` の時刻基準の節):
  - `tb::ensure`: TRCENA を立て、DWT のロックがあれば (LSR.SLI かつ SLK) LAR に 0xC5ACCE55、必要なら CYCCNT = 0、CYCCNTENA を立て、
    256 サイクルの空回しで CYCCNT が 128..16384 進むことを確かめる (`counter_moved`)。
  - 起動時 (`PF tb at=0`)、10 s の待ちの後 (`PF tb at=1`、CYCCNT = 0 から)、各フェーズの頭、各線の前 (TRCENA が落ちていたら再設定) で呼ぶ。
    ストリームの開始 (`diag::stream_start`) では確認なしで再設定するだけ。
  - それでも CYCCNT が進まなければ、そのフェーズは SysTick (コアクロック、1 ms の再ロード) の現在値を積算して計る (`DownAcc`、`tb=1`、線の `f` の bit 7)。
    SysTick も使えなければ何も駆動しない (`dead=true`、`tb=2`)。駆動窓は従来どおり `DRIVE_ITER_MAX` (48 回) でも打ち切る。
  - フェーズの `us` は SysTick の ms 以上にする (`phase_us`)。CYCCNT が途中で止まっても hold の積算が短く見えない。
  - hold の SysTick 上限 (`hold_over`) は nCONFIG を Low にした直後 (`assert_nconfig`) に外す (従来は post 標本の後の M_U2)。
- psmodel `check9` を厳しくした: `r≠1`、`ran≠31`、`rc≠1`、`xc≠1`、`tripped`/`htrip`、`dead=true`、`tb=2`、end の `restored` が true でない、
  `ncfg_low=false`、end の `tripped=true`、mcfg 行がない、のどれでも終了コード 1。全フェーズで駆動されなかった線は `not-measured`。
- ELF: `tools\pinfind\out\netgd-pinfind-sweep9b-f377fe36.elf` (SHA-256 cd2876faa23a0cc978b6b1caa1a41627092648164edc40e526c671176825fb67)。実機では未実行。

### 手順 (sweep9b)

§10 と同じ。`$E` を sweep9b の ELF にする。PFGO を書いてから `probe-rs reset` で始める方法のままでよい
(reset のセッションが閉じて DEMCR が 0 になっても、ファームが 10 s の待ちの後と各フェーズで有効にし直す)。

```powershell
$E = 'H:\OpenGDEmu-stage0\tools\pinfind\out\netgd-pinfind-sweep9b-f377fe36.elf'
```

ログで見るところ: `PF tb at=1 ... ok=true` (demcr=0x00000000 なら probe-rs が消していたことの確認)、各 `ph` 行の `dead=false tb=0`、試行行の `us`/`w`/`pw` が 0 でないこと。
`tb=1` は SysTick で計ったという注記 (結果は使える)。
