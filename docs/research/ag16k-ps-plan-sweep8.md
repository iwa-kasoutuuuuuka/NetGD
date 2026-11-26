# AG16K PS 構成：EP2C5 用の何もしない stage-0 を全量 1 回（ps-sweep8、2026-11-26）

前回 (ps-sweep7) の計画は `ag16k-ps-plan-sweep7.md`。今回は Fable の監査で付いた条件 (試験 7 通り、ゲート、全量ロードの規則) をそのまま実装したもの。CONF_DONE が上がり得る最初のビルド。実機では未実施。

## 1. 確かめたいこと

sweep7 の問い (このチップは EP2C5 のストリームを最後のフレームの手前まで EP2C5 と同じように受け付けるか) を、ピンをすべて入力にした何もしない EP2C5F256C8 用の stage-0 (`stage0.rbf`) で繰り返し、モデルどおりなら 1 回だけ全量を送って CONF_DONE が上がるかを見る。

- stage0.rbf はほかのブランチの CI で作ったもの：`H:\OpenGDEmu-ep2c5\out-ci\run3\stage0-ep2c5-rbf\stage0.rbf`、48,342 バイト、sha256 `ad0325fa25c1c040bb5f464e5d42aebbc2983cdd4f711988bf72077ec461c775`、POSIX cksum 1021383474。リポジトリには入れない。
- **危険な古いファイル** (同じ名前、`out-ci\stage0-ep2c5-rbf\stage0.rbf`、48,363 バイト、sha256 9bbdb274…) は使わない。今は `stage0.rbf.BAD-run1-nCEO-drives-GND` に改名されている。build.rs は長さ・sha256・cksum のどれか 1 つでも違えばビルドを止める (この古いファイルを指定して止まることを確認済み)。psmodel の `load_stg` も同じ 3 つで拒否する。
- 構造は OpenGDEMU.rbf と同じ 976 ビットのフレーム (ブロック 1、0x80 の列、引き伸ばされた単位 6 つ、フレーム 1,271 個 = CRC ブロック 1,278 個)。1,278 個すべてがモデルの CRC を通る。違いはヘッダのオプションバイトだけ (0x11・0x1a・0x23 が DE。v5.5 の OpenGDEMU.rbf は D6)。
- 切り位置 (psmodel `cut_points`)：フレーム 1268 の終わり 48,230、フレーム 1269 の終わり 48,263、フレーム 1270 の終わり = 末尾の FF の列の始まり 48,295 (そこから FF x47)。

## 2. 方式 (ps-sweep3〜7 と同じ枠 + ゲート付きの全量 1 回)

- 電源 1 回。切った試験 7 通り (#0〜#6) のあと、ゲートを通ったときだけ全量ロードを **1 回** (再試行なし)。
- 切った試験は sweep7 と同じ：DCLK ごとに PB2 (nSTATUS) と PB1 (CONF_DONE) を同じ PDSR の読み込みで見る。nSTATUS low で止める (その clk を記録)。CONF_DONE high なら sweep7 と同じ CONF_DONE ガード (`confdone_trip`：DCLK/DATA0 を入力に戻し、nCONFIG を Low、run 終了、`PF s8 CONFDONE_TRIP`)。プロファイルは末尾クロック 0、パディング 0。
- 切った試験は 48,230 バイト (フレーム 1268 の終わり) を超えない (psload と pinfind.rs のコンパイル時検査)。全量ロードだけがその先を送る。
- ファームには stage0.rbf を丸ごと埋め込む (build.rs が LZMA 化、stdin 経由、OUT_DIR のみ。48,342 → 3,294 バイト)。起動時の事前検査で、3 本の LZMA (AG16K stage-0、圧縮版、stage0.rbf) を全部展開して長さと cksum を確かめてから何かを動かす。
- 安全の枠は変えない：動かすのは PA23 (DATA0)・PA24 (DCLK) だけ、PA25 (nCONFIG) は Low に引くだけ (解放はプルアップ)。PFRN (GPBR3) の一回限りマーカー、30 s の制限 (SysTick フック)、終了時 nCONFIG Low。
- ビルド：`cargo build --release --no-default-features --features ps-sweep8` (mcu/netgd、ps-sweep4〜7 とは同時に有効にできない)。stage0.rbf の場所は `NETGD_STAGE0_EP2C5_RBF` で変えられる (既定は上の CI 成果物)。ELF は `tools/pinfind/out/netgd-pinfind-sweep8-f377fe36.elf`。
- 先頭行：`PF s8 hdr rc=2379527099 cc=1464191408 n=8 cut=48230 ns=<推定> sc=1021383474 sl=48342 d6=false`。
- オプション `ps-sweep8-d6` (既定 OFF)：stage-0 の全バイト (切った試験と全量) で 0x11・0x1a・0x23 を DE → D6 に書き換えて送る。埋め込みと事前検査の cksum は元のファイルのまま。予測は D6 でも全部同じ (ヘッダはモデルの CRC に入らない)。後の回のために用意しただけ。

## 3. 試験と予測

見方：オフセットは rbf のバイト。「出力」は展開後のビット番号。数字は落ちる clk、「なし」は最後まで落ちない (r=1、clk = バイト数 x 8)。crc = フレーム / CRC モデル、dec = 26 グループの規則。本命は太字 (stage-0 は crc、対照は dec)。予測は `python tools/pinfind/psmodel.py --sweep 8` で計算し直したもので、Fable の数字と全部一致した。

| # | 試験 | 長さ | crc | dec | 備考 |
|---|---|---|---|---|---|
| 0 | AG16K stage-0 (対照) | 1024 | なし | **582** | sweep6/7 の対照と同じ |
| 1 | stage0[0..2304) | 2304 | **なし** | (751) | フレーム 0〜32 |
| 2 | #1 + 0x603 bit 0 を反転 (ワイヤ 12,312、出力 33,500、フレーム 9) | 2304 | **12707** | (751) | フレームの終わり 34,448 はグループ境界 (+3) |
| 3 | stage0[0..48,230) (フレーム 1268 の終わり) | 48230 | **なし** | (751) | CONF_DONE は low のまま (上がればガードが止める) |
| 4 | #3 + 0x5e5e bit 0 を反転 (ワイヤ 193,264、出力 630,836、フレーム 621) | 48230 | **193535** | (751) | 境界 (+3) |
| 5 | #3 + 0xbbd5 bit 0 を反転 (ワイヤ 384,680、出力 1,259,376、フレーム 1265) | 48230 | **385067** | (751) | 境界 (+3) |
| 6 | AG16K stage-0 (対照 2 回目) | 1024 | なし | **582** | |
| 7 | 全量 (ゲート付き、1 回だけ) | 48342 | なし | - | 386,736 クロック + DATA=1 を最大 64。CONF_DONE はモデルの外 |

- 反転したビットはどれもリテラル。位置と出力ビットとフレームは Python のテスト (Sweep8Real) が実ファイルで確認する。
- 予測は表 (`common/psload/src/sweep8.rs` の `expect`) に書いてあり、Python のテストが「表 = モデルの計算」を DE・D6 の両方で確かめる。
- 時間：2.93 µs/ビットで切った試験が約 3.5 s、全量が約 1.13 s、保持 1 s。見積もりの上限 (4 µs/ビット、1 試験 100 ms、全量 2,758 ms) でも約 8.3 s。30 s に十分入る。

## 4. ゲート (`psload::sweep8::gate`、pinfind.rs `gate8`)

#6 の報告の直後 (sweep が途中で止まっていないときだけ) に 1 回評価する。

- #0・#6：r=0 (DCLK 標本で落ちた) かつ clk = 582。
- #1・#3：r=1 (データの終わりまで落ちず、CONF_DONE low、パディング 0) かつ解放時 nSTATUS high かつ clk = 長さ x 8。
- #2・#4・#5：r=0 かつ clk が予測と **完全に一致** (12707 / 193535 / 385067)。
- 1 つでも外れたら全量は送らない。`fail` はビット i = 試験 i が外れた。外れた試験ごとに `PF s8 gate miss a= want_drop= want= ran= r= clk= pb2=` を出す。
- さらに、sweep が `Done` で終わったこと (CONF_DONE ガードやデッドラインで止まっていない)、残り時間が全量の見積もり + 2 s (= 4,758 ms) 以上あること。
- ログ：`PF s8 gate ctl=<対照が 582> pick=<7 / 255> full=<1 送る / 0 ゲート不合格 / 3 時間不足> left_ms= fail= need_ms=`。送らないときは `PF s8 full skipped: gate=<0/1/2> sweep_done= tripped=` (gate=2 はゲートまで届かなかった)。

## 5. 全量ロード (`psload::sweep8::full_load`、pinfind.rs `full8`)

既存の CYCLONE2 プロファイル (再試行 3 回、DATA=0 のパディング最大 16,384、パディング中 nSTATUS を見ない) は使わない。この sweep のプロファイルからは待ち時間とビット時間だけを使い、終わり方は自前。

1. sweep が Low にしている nCONFIG を 2 ms 後に解放し、nSTATUS が上がるのを待つ (上がらなければ r=6)。続いて sweep と同じ守られたハンドシェイク (nCONFIG Low → nSTATUS が追従、解放 → 上がる)、CONF_DONE low の確認 (high なら r=8、クロックは出さない)、DATA0/DCLK がプルアップで high の確認、出力にする、50 µs。
2. stage0.rbf の全バイトを送る。**DCLK の立ち上がりごとに** PB2 と PB1 を同じ PDSR で読む (`LinePins::lines`、ガードもデッドラインのマスクもなしの生の値)。
   - CONF_DONE high：その標本で止める (次の DCLK エッジは出ない)。r=1。
   - nSTATUS low：止める。r=2 (デッドラインなら r=7)。
3. データが尽きても CONF_DONE が low なら、DATA=1 で最大 64 クロック。各クロックのあとに同じ標本を取り、CONF_DONE high / nSTATUS low で止める。64 で上がらなければ r=3。
4. 止めたら、まず DCLK / DATA0 を入力に戻す (標本は DCLK high のときに取るので、プルアップで high のまま。エッジなし)。
5. **CONF_DONE が上がったとき**：その clk をすぐにログに出し (`PF s8 CONF_DONE high at clk N (bytes, pad, lines)`)、nCONFIG を解放したまま 1 s 保持する。保持中に PB1/PB2 を 5 回 (0・250・500・750・1000 ms) 読む。そのあと nCONFIG を Low。デッドラインで途中で終わったら保持もそこで終わる (フックが nCONFIG を Low にしている)。
6. それ以外の終わり方では nCONFIG をすぐ Low。
7. どの場合も nCONFIG Low のあとに PB1/PB2 を 4 回 (0・1・11・111 ms) 読む。返るときは必ず nCONFIG Low。
- ログ：`PF s8 full r= clk=<DCLK エッジ数 (データ + パディング)> bytes= pad= stop=<止めた標本> tripped= ms= hold=[5 個] post=[4 個]`。標本の値はビット 0 = PB2 (nSTATUS)、ビット 1 = PB1 (CONF_DONE) (3 = 両方 high、255 = 取っていない)。終わりの行 `PF s8 end ... cdtrip= full=<r>`。
- 初期化用の追加クロックは送らない (指示どおり CONF_DONE で即停止)。

## 6. 結果の読み方

- #0・#6 が 582 でなければ、他は読まない (条件が変わった)。ゲートも閉じる。
- **CONFDONE_TRIP** が切った試験で出たら、それだけで大きな結果 (フレーム 1268 までで CONF_DONE が上がった = EP2C5 の規則と違う、または PB1 が CONF_DONE でない)。run はそこで終わり、全量は送らない。
- #1〜#5 がどれか外れたら、その clk が「どこが EP2C5 と違うか」(sweep7 の読み方と同じ)。全量は送らない。
- 全量：
  - r=1 で clk が 386,736 付近 (データの最後か、パディングの数クロック以内)：CONF_DONE が EP2C5 と同じ位置で上がった。保持中の hold が 3 のまま (CONF_DONE high・nSTATUS high) なら構成が保たれている。post が 0 (nCONFIG Low で両方下がった) になれば、PB1 が CONF_DONE であることの裏付け。
  - r=1 で clk がずっと手前：最後のフレームより前に CONF_DONE が上がった (要検討)。
  - r=3 (64 クロック足しても上がらない)：フレームは通ったが最後の段階 (末尾の FF の列や初期化) が違う。次は D6 版 (`ps-sweep8-d6`) か、パディングの規則を変える。
  - r=2：その clk の位置が違う所。
- 電流の変化 (保持中) も見ておくと良い。

## 7. 道具

- `common/psload/src/sweep8.rs`：表 (`Src8::Real` / `Src8::Stg`、`cut`、`flips`、`expect`)、ファイルの定数 (長さ、cksum、切り位置、ヘッダのオプションバイト、`HDR_D6`)、コンパイル時の検査、時間の見積もり、`byte_at` / `stg_byte` / `sent` / `sent_full`、ゲート (`meets` / `gate` / `controls_agree`)、全量ロード (`LinePins`、`full_load`、`FullReport`、`FR_*`)。`guarded.rs` の `wait_nstatus` を crate 内に公開した (動作は変えていない)。
- `common/psload/tests/sweep8.rs`：表、送るバイト (D6 を含む)、ゲート (どの試験がどうずれてもそのビットだけ立つ)、全量ロードを模型で (CONF_DONE のあとエッジなし、保持 1 s で nCONFIG は解放のまま、パディングは DATA=1 で 64 まで、nSTATUS low、デコード失敗、短い、デッドライン、開始時 CONF_DONE high、再開時 nSTATUS が上がらない)、実ファイルがあれば長さ・cksum・ヘッダ・FF の列。
- `mcu/netgd`：`ps-sweep8` (= ps-sweep3 + この表 + 全量)、`ps-sweep8-d6`。build.rs `stg8_stream` (長さ・sha256・cksum・ヘッダ・FF の列を確認して LZMA に)、main.rs `BITSTREAM_STG8_LZMA` と 3 本目の source、pinfind.rs (CONF_DONE ガードを sweep8 にも、`LinePins` の実装、`gate8`、`full8`、ログ)。sweep7 の機械語は変わっていない (再ビルドしてフラッシュイメージを比べ、違いはパニック位置の行番号 5 バイトだけ)。
- `tools/pinfind/psmodel.py --sweep 8 [--d6] [--stg PATH] [--log run.txt]`：表 (`parse_table8`)、送るバイト (`build8`、`d6_patch`)、予測と表の突き合わせ、反転ビットの位置、全量のブロック数、ログの s8 行 (gate / gate miss / full / CONF_DONE / skipped / end) の読み取りとゲートの再計算 (`gate8`)。
- `tools/pinfind/tests/test_psmodel.py`：Sweep8Table、Sweep8Real (実ファイルがあれば、D6 でも予測 = 表、危険な古いファイルを拒否すること)。

## 8. 不確かな点

- CONF_DONE が上がる正確な clk はモデルの外 (EP2C5 なら最後のデータビットの直後のはず)。パディング 64 で足りるかも未確認。
- CONF_DONE で即停止するので、初期化 (user mode への移行) に要るクロックは送らない。stage-0 は全ピン入力なので user mode に入らなくても危険はないが、INIT_DONE 相当の挙動は見えない。
- 保持中は nCONFIG 解放のまま (FPGA が構成済みなら stage-0 の全入力の回路が動いている状態)。1 s で必ず Low にする。
- ファームの接続部分 (pinfind.rs の `gate8` / `full8`) はホストテストがなく、`cargo check` / ビルドと psload 側の模型テストで確かめただけ。
