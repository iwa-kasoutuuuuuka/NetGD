# AG16K PS 構成：候補 33 本はどの F256 ボールか（ps-sweep10、2026-11-27）

前回 (ps-sweep9 / sweep9b) の計画は `ag16k-ps-plan-sweep9.md`、結果は `ag16k-ps-runs-20261124.md` §16。今回は Fable の「Run 2」をそのまま実装したもの。実機では未実施。

## 1. 確かめたいこと

sweep9b で次のことが分かった。

- 全入力の EP2C5F256C8 stage-0 は、CONF_DONE の後にファイルの残り 17 クロックを送ると user mode に入る。
- MCU の候補 33 本 (v5.5 の SMC D0〜D15、A0〜A8、NRD、NWE、NCS3、NBS1、IRQn PA22、RSTn PA30、PA21、PA28) はすべて FPGA の user I/O につながっている。未構成のときは弱いプルアップで 0.2 µs で戻り、user mode では 1 ms 以上 Low のまま残る。

今回は、各線が F256 のどのボールにつながっているかを調べる。

## 2. 方式：弱プルアップの符号

- 素材は ep2c5 ブランチの CI で作った 10 本の「プルアップ符号」ビットストリーム (`pullcode_k<k>.rbf`、k = 0..9、CI run 45825036847、全 variant のゲート PASS)。設計は `H:\OpenGDEmu-ep2c5\docs\research\ep2c5-pullcode.md`。
  - stage-0 と同じ全入力の設計。各 user I/O ボールに、10 ビット中 1 が 5 個の符号 (定重み符号) を割り当てる。
  - variant k では、符号のビット k が 1 のボールだけ `WEAK_PULL_UP_RESISTOR ON`、ほかのポートは OFF。バスホールドは全ポート OFF。
  - 専用クロック入力の 8 ボール (H1 H2 J1 J2 H15 H16 J15 J16) は弱プルアップを持てないので、符号に入っていない (全 variant でプルアップなし)。
- variant ごとに全量ロードして user mode に入れ、sweep9 と同じ測定 M をする。
  - プルアップのあるボールにつながった線は速く戻る (20 µs の読みで High)。ビット 1。
  - プルアップのないボールの線は 1 ms 以上 Low のまま。ビット 0。
- 10 回の読みのビット列が、その線のボールの符号になる。重み 5 の符号語なら、符号表からボールが一意に決まる。

## 3. 埋め込むファイル (`psload::sweep10::VARIANTS`、build.rs `pullcode_streams`)

- 10 本とも LZMA で埋め込む (各 4.3〜4.4 KB、計 43,829 B)。gate のために stage0.rbf (3,294 B) も残す。
- 読む場所は `NETGD_PULLCODE_DIR`、既定は `../../../OpenGDEmu-ep2c5/out-ci/pullcode-run2` (= `H:\OpenGDEmu-ep2c5\out-ci\pullcode-run2`)。
- build.rs が variant ごとに、長さ・SHA-256・POSIX cksum・ヘッダのオプション DE・ヘッダのビット数・末尾の ff の開始位置を確かめる。1 つでも違えばビルドを止める。
- 最初の CI run (45824026037、`pullcode-run1`) は fit に失敗していて正しいビットストリームがない。パスに `pullcode-run1` が入っていれば、それだけでビルドを止める (そこから来たファイルはハッシュでも落ちる)。
- ファーム (`v10`) は build.rs が出した長さ・cksum・ff の位置が psload の表と同じことを、コンパイル時に確かめる。
- 実行前の precheck で、10 本すべてを最後まで展開して長さと cksum を確かめる。違えば何も駆動しない。
- rbf のバイトはリポジトリに入れない (OUT_DIR だけ)。

| k | 長さ (B) | sha256 (先頭) | POSIX cksum | ヘッダのビット数 | ff の開始 | CONF_DONE の予測 |
|---|---|---|---|---|---|---|
| 0 | 48461 | 20b07d4c | 1874650490 | 387688 | 48414 | 387671 |
| 1 | 48465 | 236b9685 | 2051154250 | 387720 | 48418 | 387703 |
| 2 | 48479 | cc9e6fa4 | 1019143715 | 387832 | 48432 | 387815 |
| 3 | 48497 | ee1fec39 | 1627023617 | 387972 | 48449 | 387955 |
| 4 | 48505 | 5edaaf2d | 3382079180 | 388036 | 48457 | 388019 |
| 5 | 48481 | 742eff4c | 4160030189 | 387844 | 48433 | 387827 |
| 6 | 48497 | 4d83e01e | 3242024358 | 387976 | 48450 | 387959 |
| 7 | 48485 | 85bcc931 | 3487395727 | 387880 | 48438 | 387863 |
| 8 | 48483 | e750e5e4 | 973662208 | 387860 | 48435 | 387843 |
| 9 | 48499 | e11d0dd1 | 871014907 | 387992 | 48452 | 387975 |

長さ・sha256 は `ep2c5-pullcode.md` と各 `gate.txt` の値と一致した。cksum はファイルから計算した。

## 4. CONF_DONE の予測

- stage0.rbf では CONF_DONE がヘッダのビット数 386,736 の 17 クロック前 (386,719) で上がった (sweep8・sweep9b で同じ)。
- 予測は各 variant で「ヘッダのビット数 − 17」。Fable の値と 10 本とも一致した。
- k3・k4・k5・k8 は、ヘッダのビット数がファイル長 × 8 より 4 少ない (ファイルの最後に半バイトの詰め物がある)。この 4 本だけ「ファイル長 × 8 − 17」より 4 小さい。Fable の言う半バイトのずれはこれ。
- psmodel のフレームモデルでも計算し直した (`psmodel.py --sweep 10 --model`)。stage0 で CONF_DONE が上がった展開後の出力ビット (1,265,471。フレーム 1270 の終わりから 287 ビット後) が、各 variant で何クロック目に来るかを数えた。10 本ともヘッダからの予測と同じ値になり、どの variant も全 CRC ブロックを通る。
- 許容は ±8。ファームは実際の値をログに出し、外れれば `dok=false` を付ける。外れても、その variant の残りと測定は続ける (ファイルはハッシュで固定した全入力の設計なので)。psmodel は外れを異常として終了コード 1 にする。

## 5. 実行の流れ (`psload::sweep10::run10`、`variant_load`)

電源 1 回。再試行なし。

1. ゲート：sweep9 と同じ 2 試験 (#0 AG16K 対照 1024 B は 582、#1 stage0[0..2304) + 0x603 bit 0 反転は 12707)。どちらも r=0 で clk が完全に一致しなければ、そのあとは何もしない。予測は sweep9 と同じ (psmodel で計算し直した)。
2. **M_U**：nCONFIG Low のまま測る (スロット 0)。
3. variant k = 0..9 の順に、次を行う。
   1. sweep8 と同じ開始処理 (再アーム、守られたハンドシェイク、CONF_DONE low、DATA0/DCLK が high、出力にする)。
   2. ストリームを送り、DCLK の立ち上がりごとに PB1/PB2 を見る。CONF_DONE が high になったらその標本で止める (sweep8 の規則)。ここで hold の SysTick 上限を張る (`m9::hold_start`、1,000 ms)。
   3. 止めたバイトの残りのビットとファイルの残りを本当のデータで送る。続けて DATA=1 を 512 クロック送る。クロックごとに nSTATUS を見て、Low なら止める。
   4. DCLK/DATA0 を入力に戻し、測定 M (スロット k+1)。
   5. nCONFIG を Low にし、sweep8 と同じ post 標本 (0・1・11・111 ms) を取る。そのあとで、その variant のログ行を出す (nCONFIG Low の間)。
   - CONF_DONE が上がらなかった variant は測らず、次の variant に進む。
   - 各 variant の前に、締め切りまでの残り時間がその variant の予算 (1,825 ms + 余裕 500 ms) 以上あるかを見る。足りなければそこで止める (`stop=1`)。
4. **M_U2**：nCONFIG Low で測る (スロット 11)。
5. 最後に nCONFIG Low、全候補線をブート時の状態に戻して照合する (end の `restored`)。

各 variant の hold (CONF_DONE から nCONFIG Low まで) は約 40 ms の予定 (残り ≤ 21 クロック + 512 クロックで約 1.6 ms、測定 1 回で約 36 ms)。2 重に制限する。

- psload の勘定 (`HOLD_CAP_US` = 900 ms)。残りと追加クロックと測定 1 回 (多めに 60 ms) が収まらなければ始めない。
- ファームの SysTick フック (`HOLD_HARD_MS` = 1,000 ms)。CONF_DONE で張り、nCONFIG Low の直後 (`assert_nconfig`) で外す。超えれば nCONFIG を Low にして run を終える。

## 6. 時間

- 予算 (4 µs/bit で計算)：variant 1 本 1,825 ms、ゲートの後の全体 18,364 ms、run 全体 18,670 ms。ファームのゲートは「残り時間 ≥ 18,364 + 2,000 ms」を確かめてから始める。
- 実際の見込み：sweep9b の全量は約 1.3 s (2.9〜3.0 µs/bit)。variant 1 本は約 1.3 s + 測定 36 ms + post 111 ms で約 1.45 s。10 本で約 14.5 s、M_U/M_U2 を足して約 15 s。
- 締め切り (30 s) は 10 s の待ちの後から数える。ゲートの終わりで残り約 29.8 s。1 回のビルドで収まるので、2 つに分けていない。
- リセットからの合計は、precheck (13 本の展開: 実ストリーム・圧縮ストリーム・stage0 と 10 本の variant) + 10 s の待ち + 約 15 s。ホストは 30 s ほどつないだままにする。

## 7. 測定 M と線

sweep9b と同じもの (`m9::phase`、`drive_one`)。変更はない。

- 候補の 33 本を表の順に 1 本ずつ。MCU のプルアップを切り、オープンドレインで約 1.5 µs だけ Low に引く。High には決して駆動しない。
- 駆動中に High を読んだら衝突として、すぐ放す。その線は以後のフェーズでも駆動しない。
- 放した後、0.2・1・5・20・100・1000 µs の時点で読む。そのあとブート時の状態に戻し、照合する。
- 時刻基準は sweep9b と同じ。各フェーズの頭で `tb::ensure` (DWT CYCCNT)。だめなら SysTick (`tb=1`)。どちらもだめなら駆動しない (`dead=true`)。
- 触るのは候補の 33 本だけ。禁止の線 (`FORBIDDEN`) と PS の 5 本は、sweep9 と同じ 3 か所で検査している。

ファームの変更点：

- 結果のスロットを 12 に増やした (`m9::NSLOT`)。
- hold の上限を張る場所を `m9::phase` の中から呼び出し側に移した (`m9::hold_start`)。sweep9 は M_C0 の直前に張り、動作は同じ。

## 8. 予測 (`psload::sweep10::EXPECT`)

Fable の表を `ep2c5_pullcode.csv` と `ep2c5_padmap.csv` (ep2c5 ブランチ 6a9adddf) と突き合わせた。ボールの符号は 33 本とも CSV の値と同じだった。v5.5 の信号名も padmap と合う (PB7 = MCU_NBS[0] の N11、PB19 = MCU_NRE の M12)。

| MCU | ボール | 符号 k0..k9 | | MCU | ボール | 符号 k0..k9 |
|---|---|---|---|---|---|---|
| PB9 D0 | M11 | 1101000011 | | PC2 A4 | R4 | 1110000110 |
| PB10 D1 | L11 | 0010111100 | | PC3 A5 | T4 | 0001110110 |
| PB11 D2 | T14 | 1101000101 | | PC4 A6 | P4 | 1110001001 |
| PB12 D3 | R13 | 0010111001 | | PC5 A7 | P5 | 0001110101 |
| PB13 D4 | R12 | 1101001001 | | PC6 A8 | T3 | 1110001010 |
| PB14 D5 | N12 | 1100111000 | | PB19 NRD | M12 | 0011000111 |
| PB15 D6 | T7 | 0001111100 | | PB23 NWE | K2 | 0001001111 |
| PB16 D7 | T8 | 0010010111 | | PC17 NCS3 | R8 | 1101100100 |
| PB25 D8 | K1 | 1110101000 | | PC15 NBS1 | T9 | 0010011011 |
| PB26 D9 | K4 | 0001010111 | | PA22 IRQn | T11 | 0010011110 |
| PB27 D10 | K5 | 1110100100 | | PA30 RSTn | R9 | 1101100010 |
| PB28 D11 | J4 | 1110100001 | | PA21 CLK48 | H16 | 専用クロック、符号なし → 0000000000 |
| PB29 D12 | P3 | 1110010001 | | PA28 | R14 | 0010111010 |
| PB30 D13 | L4 | 0001101110 | | | | |
| PB31 D14 | M4 | 1110001100 | | | | |
| PB6 D15 | T12 | 0010110101 | | | | |
| PB7 A0/NBS0 | N11 | 1101001100 | | | | |
| PB8 A1 | R11 | 1101011000 | | | | |
| PC0 A2 | R5 | 1110000101 | | | | |
| PC1 A3 | T5 | 0001111001 | | | | |

- PA28 の R14 は v5.5 に信号がない (GND*、空きの Column I/O)。Fable の推定。
- どの variant でも、予測で High になる線と Low のまま残る線の両方がある (コンパイル時に確認)。だから、どの variant の測定も、その variant が user mode に入ったかの対照を兼ねる。

## 9. 判定 (`psmodel --sweep 10 --log run.txt`)

線ごとのビット (psload `code_bit`、psmodel `code_bit10`)：

- 20 µs の読みが High で 1 ms の読みも High なら **1** (速い。プルアップあり)。
- 20 µs も 1 ms も Low なら **0** (1 ms 以上 Low。プルアップなし、user mode)。
- それ以外 (20 µs〜1 ms の間に戻った、など) と、駆動しなかった線 (衝突・スキップ) は **?** (ビットなし)。

線ごとの分類：

- **ball**：重み 5 の符号語。符号表 (`ep2c5_pullcode.csv`、`--code`) からボールを引く。表にない符号語は "unknown codeword"。
- **all-0**：10 回とも Low。どの variant でもプルアップがない (専用クロックのボール、または符号に入っていないボール)。PA21 の予測 (H16) はこれ。
- **all-1**：10 回とも速い。外のプルアップや駆動源がある、または user mode に入っていない。
- **weight**：重みが 5 でも 0 でも 10 でもない。
- **ambiguous**：? が 1 つでもある (どの variant かを注記に出す)。
- **not-measured**：どの variant でも測っていない。

各線について、得たボール・予測のボール・一致 (`=`) か不一致 (`MISMATCH`) を出す。M_U・M_U2 で速くなかった線、衝突した線は注記に出す。同じボールが 2 本の線に出たら警告する。

終了コードが 1 (異常) になる条件：

- ゲートが予測と違う、gate 行の `fail` が計算し直した値と違う、variant が skipped。
- pins 行・mcfg 行・s10 cfg 行・s10 run 行・end 行のどれかがない。ファームの線の表や variant の表 (長さ・cksum・予測) が psload と違う。
- 10 本すべてが始まっていない (`nvar`、`stop`)、10 本すべてを測っていない (`nmeas`)、スロットが 12 個そろっていない (`ran`)。run の `tripped`・`htrip`。
- variant ごとに：v 行がない、`r≠1`、CONF_DONE が予測から ±8 を超えて外れた、ファームの `dok` や `pred` が計算し直した値と違う、`rc≠1`、`xc≠1`、`tripped`/`htrip`、測っていない、測定直前の `line≠3`。
- スロットごとに：ph 行がない、`dead=true`、`tb=2`、m 行がない、m 行が 33 本でない、走っていないスロットの m 行、重複した m 行。
- どれかの variant で、1 ms 以上 Low の線が 1 本もない (その variant は user mode に入っていない)。
- end の `restored` が true でない、`ncfg_low=false`、end の `tripped=true`。

不一致・ambiguous・衝突は結果として表に出す (それだけでは終了コード 1 にしない)。

## 10. ログ

sweep9 と共通の行 (hdr、pins、mcfg、tb、試行、gate、end) はそのまま `PF s9 ...` で出る。新しい行は次のとおり。

```text
PF s10 cfg nv=10 len=[..] ck=[..] pred=[..] tol=8 lz=[..] slots=12 var_ms=1825 budget_ms=18670
PF s10 v k=<0..9> r= clk= pred= dok= bytes= pad= stop= rest= rc= extra= xc= hold_us= tripped= htrip= ms= meas= line= post=[4]
PF s10 ph=<slot> pdsr=[A, B, C] us= n= late= drive= dead= tb=
PF s10 m ph=<slot> f=[33] lv=[33] up=[33]
PF s10 v k= not started: left_ms= need_ms=          (時間が足りないとき)
PF s10 run ran=<12 ビット> nvar= nmeas= stop=<0|1 時間|2 トリップ> at= tripped= htrip= ms=
PF s9 end Done ms= tripped= ncfg_low= cdtrip= full=<測った variant 数> restored=
```

- スロット：0 = M_U、1..10 = variant k0..k9、11 = M_U2。
- `m` 行は 1 スロット 1 行に詰めた。`f`・`lv` は sweep9 と同じ意味。`up` は 100 ns 単位の u8 で、254 は 25.4 µs 以降、255 は 1 ms 以内に High を読まなかった。
- variant の行と測定の行は、その variant の nCONFIG Low の後に出す。M_U と M_U2 の行は run の最後に出す。
- RTT の量：m 行 1 本約 105 B (rzcobs 込みで約 120 B) × 12、ph 行約 40 B × 12、v 行約 60 B × 10、そのほか約 0.6 KB で、合計約 3.1 KB。ログは run の途中で少しずつ出るが、ホストが読んでいなくても収まるように 4 KB にした (build.rs の `sweep9_rtt` がそのまま 4096 未満を拒む)。

## 11. 安全

sweep9b と同じ枠。

- PFGO のアーム語 (GPBR3)。precheck の直後、何も駆動する前に PFRN に書き換える。
- 駆動するのは候補の 33 本だけ。オープンドレインの Low だけで、1 本あたり約 1.5 µs。High には決して駆動しない。
- 測定のたびにブート時の状態へ正確に戻し、照合する。`fpga_off` はまず全候補を戻す。
- 各 variant の hold は 1 s 以下 (上限 2 つ、§5)。
- 終了時は nCONFIG Low。30 s の締め切り。DWT の確認と SysTick への切り替え。
- PA23/PA24/PA25/PB1/PB2 の使い方は sweep8・sweep9 と同じ。
- 弱プルアップ (数十 kΩ) は、相手が出力しているボールにはほとんど電流を流さない (`ep2c5-pullcode.md` の注意)。sweep9b で 33 本は 0.2 µs で戻る弱プルアップのある user I/O と分かっているので、今回の variant で増えるのは、その一部のボールの弱プルアップを user mode でも残すことだけ。

## 12. ビルドと手順

ビルド (mcu/netgd、`target/openmenu.map` を退避して戻す)：

```text
DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-sweep10
```

- ELF：`tools\pinfind\out\netgd-pinfind-sweep10-f377fe36.elf`
- SHA-256：6b11c41512e4d39225008d36b9350f26a514e891d81a145e03fc5046d5fef7a3
- フラッシュ：96,996 B / 128 KB (vector 184 + text 29,212 + rodata 5,664 + data 2,016 + flash1 59,920)。
- RAM：.data 2,016 + .bss 268 + .uninit 4,096 (RTT 4 KB)。

実機の手順 (sweep9b と同じ PFGO 方式。PowerShell 5.1 で 1 行ずつ)：

```powershell
$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'
$E = 'H:\OpenGDEmu-stage0\tools\pinfind\out\netgd-pinfind-sweep10-f377fe36.elf'
probe-rs download @P --verify --binary-format elf $E                                   # 1
# 2 (任意): DC の電源を切り、Pico を抜いて 60 s 以上待つ。DC の電源を入れ、Pico をつなぐ
probe-rs read @P b32 0x400e0740 1; probe-rs read @P b32 0x400E129C 1                   # 3: CHIPID、GPBR3
probe-rs write @P b32 0x400E129C 0x4F474650; if ($?) { probe-rs reset @P }             # 4
probe-rs attach @P --no-catch-hardfault --no-catch-reset --no-catch-svc --no-catch-hlt $E | Tee-Object -FilePath sweep10-run.log   # 5 (すぐに。end の行まで読んだら Ctrl-C)
probe-rs download @P --verify --binary-format elf H:\PicoSWD\census\netgd-census.elf    # 6
probe-rs read @P b32 0x400E129C 1                                                      # 7: 4e524650 を期待
python H:\OpenGDEmu-stage0\tools\pinfind\psmodel.py --sweep 10 --log sweep10-run.log  # 8
```

- 5 は 4 の直後にすぐ始める。run はリセットから precheck、10 s の待ち、約 15 s の本体で、合計 30 s 弱。
- ログで最初に見るところ：`PF tb at=1 ... ok=true`、`PF s9 gate ... fail=0`、各 `PF s10 v` の `r=1`・`dok=true`・`rc=1`・`xc=1`・`meas=true`、`PF s10 run ... nmeas=10 stop=0`、end の `restored=true`。

## 13. 道具

- `common/psload/src/sweep10.rs`：`VARIANTS`、`EXPECT`、`code_bits`・`code_bit`、スロット、`variant_load`、`run10`、`Report10`/`Run10`、時間の予算。sweep9 をすべて再公開する。
  - sweep9 の `to_conf_done`・`rest_of_file`・`extra_clocks`・`Hold`・`bits_us` を crate 内に公開した。`rest_of_file`・`extra_clocks` は引数を数のフィールドに変えただけ (sweep9 の動作は同じ。sweep9 のテストはそのまま通る)。
- `common/psload/tests/sweep10.rs`：表 (Fable の予測、半バイトの 4 本)、期待の符号、`code_bit`、模型での 10 本の実行 (スロットの順と nCONFIG の状態、各ファイルの全ビット + 1 が 512 個、on_done が残りより前、report が nCONFIG Low の後、post 標本)、予測外れの印、CONF_DONE が上がらない variant、nSTATUS の落下、時間で止まる場合、トリップ。
- `mcu/netgd`：Cargo.toml `ps-sweep10` (`ps-sweep9` を含む)、build.rs `pullcode_streams`、pinfind.rs `v10`・`sweep3::full10`・`m9::hold_start`・`m9::log_slot10`・`m9::NSLOT`、precheck、hdr の後の cfg 行。
- `tools/pinfind/psmodel.py --sweep 10 [--model] [--pcdir] [--code] [--log]`：`parse_variants10`、`parse_expect10`、`load_codes10`、`variant_files10`、`model_done10`、`code_bit10`、`parse_log10`、`decode10`、`check10`、`main_sweep10`。
- `tools/pinfind/tests/test_psmodel.py` `Sweep10`：表、期待の符号と符号表の一致、ビット、合成ログでの分類と終了コード。

## 14. 不確かな点

- **PA21・PA28**：sweep9b では両方ともプルアップのある user I/O に見えた。PA21 が v5.5 どおり H16 (専用クロック入力) なら、どの variant でもプルアップがなく all-0 になるはず。ただし sweep9b の M_U でも速く戻っていたので、専用クロック入力にも構成前の弱プルアップがあると考えないと合わない。all-0 にならず重み 5 の符号語が出れば、PA21 は普通の I/O ボールにつながっている。PA28 の R14 は推定にすぎない。
- **all-0 の解釈**：all-0 は「どの variant でもプルアップがない」ことしか言わない。専用クロックの 8 ボールのどれかは区別できない。符号に入っていないボールでも同じに見える。
- **弱プルアップの強さ**：sweep9b の M_U では 0.2 µs で戻った。これは構成前の弱プルアップ。user mode で `WEAK_PULL_UP_RESISTOR ON` にしたときの強さは測っていない。20 µs を「速い」の閾値にしたままなので、もっと弱く 20 µs〜1 ms で戻れば ? になる。生の `lv`・`up` から判定を引き直せる。
- **ビルド同士の差**：variant ごとにボールのプルアップ以外も変わっている可能性 (配置配線やオプションの差) は、ゲート (CI の .pin / fit.rpt 検査) で見た範囲でしか除いていない。
- **CONF_DONE の位置**：ヘッダのビット数 − 17 と、出力ビットのモデルの両方で同じ予測になる。stage0 の 17 がなぜかはまだモデルの外。外れても測定は続ける (§4)。
- **ファームの接続部分** (`full10`、`v10`、`log_slot10`) にはホストテストがない。cargo check / ビルドと、psload の模型テストで確かめただけ。`drive_one` は sweep9b のまま (変更なし)。
- 実機では未実行。
