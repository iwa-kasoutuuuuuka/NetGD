# v55q（v55p + CD-DA のシリアル形式レジスタ、EP2C5F256）

2026-12-01。B6（CD-DA）の実機デバッグ用。ビットストリーム（.rbf）はリポジトリに入れない。

**実機の結果（2026-12-02）**：このビットストリーム（`out/v55q/NETGD.BIT`、sha256 dc17807b…e23b）と slot 33 = **0x0500**
（`NETGD_B6_FMT=0x0500` のファーム b6v4p0500）で CD-DA のテスト音（440 / 660 Hz）がきれいに鳴った。0x0500 = SCK のボール（A3）に
SDAT、SDAT のボール（B3）に SCK、LRCK・EMPH はそのまま、右詰め、MSB から、反転なし、EMPH Low。元の並び（0x0000 など）は無音。
b6v5 からファームは 0x0500 を既定で書く（`psload::cdda::FMT_DEFAULT`）。docs/research/ag16k-ps-runs-20261124.md §45、LOG R201。

- `v55q.v`：最上位。fpga/v55p ブランチの `fpga/v55p-ep2c5/v55p.v` を元にした。
- `g1gate_p.v`：v55p のファイルそのまま（1 バイトも変えていない。VERSION は 0x0002 のまま）。
- `v55q.qsf` / `v55q.qpf`：v55p のものと名前以外同じ（ボール・IO 規格・プルアップ・駆動の強さ）。
- `v55q.sdc`：v55p のものに、音声出力の 15 ns の制約へ `DC_EMPH` を足しただけ。
- `tb/tb_v55q.v`：v55p の tb_v55p.v に slot 33 の確認を足したもの。`tb/core_stub.v`（-DLONG 用）、`tb/audio_pll_stub.v`。
- コア：`fpga/amaranth/out/OpenGDEMUCore.v`（`hw/cdda.py` に slot 33 を足して作り直したもの）。

## 1. なぜ作ったか

実機 b6v3（tools/pinfind/out/b6-4-rtt.txt）：BIOS の起動音が鳴る（CDCLK は AICA に届いている）。再生中は 5 本とも
FPGA のパッドで動き、SDAT にデータが出ている。それでも cdtest と BIOS の CD プレーヤーは無音。残るのはシリアルの
形式か、SCK / SDAT / LRCK / EMPH のボールの割り当て。形式を 1 個ずつビルドし直さずに実機で順に試せるよう、
ファームから切り替えられるレジスタを足した。

調べたこと（一次資料は iceGDROM のソースだけ。AICA の外部入力やドライブの DSP の形式を書いた資料は見つからなかった）：

- v55p の形式は iceGDROM の `fpga/source/cdda/digital_sound_output.v` と同じ：BCK = 33.8688 MHz / 12 = 2.8224 MHz、
  1 フレーム 64 BCK、LRCK High = 左、各半分は 0 が 16 ビット + サンプル 16 ビット（MSB から、右詰め）、BCK の立ち下がりで変わる。
  ソースを読んで 1 ビットずつ確かめた（`bit_counter_q[4]` でデータ、`lrck_d = ~bit_counter_q[5]`）。
- iceGDROM は EMPH を駆動しない（top.v / top.pcf に EMPH のピンがない）。v55p は Low に駆動する。
  6.0 の基板では EMPH にプルアップがある（docs/research/ag16k-ps-runs-20261124.md）。
- iceGDROM の CDDA が実機で鳴ったという記述は、作者のページ（mc.pp.se/dc/gdromemu.html）にもリポジトリの README にも
  はっきりとは書かれていない（「音声トラックの再生に使う」「サブチャンネル Q のエミュレーション」まで）。
- 音声 5 本のボール（E1 / A3 / B3 / F3 / D8）は v5.5（T144）のピン表をパッド番号で F256 に写したもの。
  実機で確かめたのは CDCLK だけ（起動音）。
  - **訂正（2026-12-02、実機）**：SCK と SDAT は逆。A3（表では SCK）が本体の SDAT、B3（表では SDAT）が本体の SCK に
    つながっているとみられる（0x0500 で鳴ったことからの推定。導通は測っていない）。CDCLK E1 は確認済み。LRCK F3 は
    0x0500 で鳴ったので正しいとみられる（左右の向きは未確認）。EMPH D8 は不明（Low に駆動して鳴っただけ）。
  - `g1gate_p.v` のボール表の注釈・`v55q.qsf` の信号名（`DC_SCK` = A3、`DC_SDAT` = B3）は v5.5 の表のまま。直すのは次の
    ビットストリームで（最上位で A3 / B3 の割り当てを入れ替え、slot 33 の既定 0 で鳴るようにする）。それまではファームが 0x0500 を書く。

## 2. slot 33（CDDA_FMT、読み書き、プライマリだけ）

リセット値 0 = v55p と同じ出力。書かないファームでは v55p と同じに動く。

| ビット | 意味 |
|---|---|
| 1:0 | 詰め方：0 右詰め（0 × 16 + サンプル、64 SCK、v55p）／ 1 左詰め（サンプル + 0 × 16）／ 2 I2S（左詰めを 1 SCK 遅らせる）／ 3 16 ビット枠（32 SCK、SCK = 1.4112 MHz） |
| 2 | LRCK 反転（1 = 左で Low） |
| 3 | SCK 反転（1 = SDAT / LRCK が SCK の立ち上がりで変わる） |
| 4 | LSB から |
| 5 | テスト音：FIFO のサンプルの代わりに 441 Hz の矩形波（±0x2000、両チャンネル）。enable が要らない。enable 中は FIFO は普通に減る |
| 7:6 | EMPH：0 Low に駆動 ／ 1 High に駆動 ／ 2・3 駆動しない（Hi-Z） |
| 9:8 / 11:10 / 13:12 / 15:14 | SCK / SDAT / LRCK / EMPH のボールに出す信号。値は「信号の番号（0 SCK、1 SDAT、2 LRCK、3 EMPH）XOR ボールの番号」。0 = 自分の信号 |

- 入れ替えはコアの中（`hw/cdda.py` の最後）。コアの `io_DC_SCK` / `SDAT` / `LRCK` / `EMPH` は「そのボールに出すもの」。
- `io_DC_AUDIO_OE[3:0]`（新しいポート）：4 本のボールの出力許可。EMPH を「駆動しない」にしたときだけ、EMPH の信号を
  運ぶボールが 0 になる。v55q.v は `core_oe` の音声 4 本の定数 1 をこれに置き換えた。CDCLK は定数 1 のまま。
- g1gate_p は変えていない：音声の 5 本はグループ 6（0xBE）が有効で、R14・DC_RSTn・H16 の条件がそろい、fault でないときだけ
  出る。衝突の見張りもそのまま（ボール 19〜23）。
- slot 33 のビットは 48 MHz 側のレジスタで、音声側（11.2896 MHz）は同期化せずにレベルとして読む。切り替えの前後 1〜2
  フレームは乱れることがある。

## 3. 試験

- `fpga/amaranth/test_cdda.py`（8 件）：既定値で v55p と同じ流れ・同じボール、32 通りの形式（詰め方 4 × LRCK × SCK ×
  ビット順）をその形式の受信モデルで復元、SCK の数（64 / 32）、4 本の 24 通りの並び（EMPH の値と Hi-Z を含む）、
  テスト音（±0x2000、50 フレームごとに反転）、最上位の slot 33（プライマリだけ、slot 29 と互いに書き換えない）。
- `fpga/amaranth/test.py`・`test_fifo.py`・`test_timing.py`・`test_top.py`：変更なしで通る。
- `tb/tb_v55q.v`（Icarus、実際のコア）：v55p の tb の全部 + slot 33（EMPH High / Hi-Z、SCK と LRCK の入れ替え、
  16 ビット枠の SCK の数、0 に戻すと元どおり、fault なし、グループ 6 の中だけ）。推奨の SMC タイミングと、きつい値
  （書き 1/6/12、読み 2/12/18）で TB PASS。`core_oe` を定数に戻す変異は FAIL になる。
- `-DLONG`（3 s、コアは stub）：g1gate_p.v は v55p のままなので v55p の結果（CI run 46223541657 で PASS）と同じはず。v55q での実行結果は docs/research/LOG.md の R200 以降。

## 4. ビルド

Quartus II 13.0 SP1（ローカル、C:\altera\13.0sp1）。作業フォルダに `v55q.qpf` `v55q.qsf` `v55q.sdc` `v55q.v`
`g1gate_p.v` と `fpga/amaranth/out/OpenGDEMUCore.v`、`fpga/Quartus/ip/audio_pll/Audio_PLL.v` を置いて
`quartus_sh --flow compile v55q`（fpga/v55p ブランチの CI と同じ並べ方）。結果の数値は LOG の R200。
出力は `out/v55q/NETGD.BIT`（= v55q.rbf、コミットしない）。

## 5. 組み合わせ

- v55q は b6v4 以降のファームと組む。`psload::b4::IMAGE` が v55q の長さ・cksum・CRC-32 なので、**b6v4 は v55p の
  `NETGD.BIT` では起動しない（esc で何も駆動しない）。b6v3 以前は v55q では起動しない。**
- ファームの順番（`psload::cdda::FMT_TABLE`、4 s ごと、84 段）は docs/research/LOG.md の R200。
