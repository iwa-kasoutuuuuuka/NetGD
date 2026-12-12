# v55r：v55q の SCK / SDAT のボールを最上位で直したもの（EP2C5F256）

2026-12-02。B6（CD-DA）で、slot 33 = 0（リセット値）のまま鳴るようにしたビットストリーム。ビットストリーム（.rbf）はリポジトリに入れない。
出力は `out/v55r/NETGD.BIT`（gitignore、コミットしない）。docs/research/ag16k-ps-runs-20261124.md §47、LOG R203。
実機：v55r で電源投入の起動とゲームの起動（LOG R209 ほか）、slot 33 = 0 のままの CD 音声（CDDA テストとゲーム中の曲、R235・R244）を確認。

- `v55r.v`：`fpga/v55q-ep2c5/v55q.v` に対して違いは 1 か所だけ（とモジュール名 v55q → v55r、v55q_sync → v55r_sync）。
  g1gate のボール 20（A3、ポート `DC_SCK`）にコアの SDAT（`io_DC_SDAT`）を、ボール 21（B3、ポート `DC_SDAT`）にコアの SCK（`io_DC_SCK`）を
  つなぐ。値と出力許可（`io_DC_AUDIO_OE` の bit 0 / 1）の両方を入れ替える。`pad_in`（衝突の見張りが読む各ボールのパッド）はボールごとのまま。
- `g1gate_p.v`：v55q（= v55p）のファイルそのまま（`cmp` で同一、VERSION は 0x0002 のまま）。
- `v55r.qsf` / `v55r.qpf` / `v55r.sdc`：v55q のものと名前（と冒頭の注）以外同じ。ボール・IO 規格・プルアップ・バスホールド・駆動の強さ・
  向きは変えていない。ポート名 `DC_SCK`（A3）/ `DC_SDAT`（B3）は v5.5（T144）の表の名前のまま（6.0 の基板では A3 が SDAT、B3 が SCK）。
- `tb/tb_v55r.v`：tb_v55q.v の SCK の数え方を B3（ポート `DC_SDAT`）に移し、A3 の数えを足した。`tb/core_stub.v`・`tb/audio_pll_stub.v` は v55q のまま。
- コア：`fpga/amaranth/out/OpenGDEMUCore.v` は v55q と同じ（作り直して同一を確認）。`hw/cdda.py` は注と定数（`BOARD_AICA`、`WRAP_V55Q`、`WRAP_V55R`）だけ。

## 1. なぜ

実機（2026-12-02、§45）：v55q で slot 33 = 0x0500（コアの「SCK のボール」に SDAT、「SDAT のボール」に SCK）のときだけ CD-DA が鳴った。
6.0 の基板では A3 が本体（AICA）の SDAT、B3 が SCK につながっているとみられる（導通は測っていない）。v55r はこれを最上位で入れ替えるので、
**slot 33 = 0 で B3 に SCK、A3 に SDAT** が出る（v55q + 0x0500 と同じボールに同じ信号）。

## 2. slot 33（変えていない）

ビットの意味は v55q の README §2 と同じ。ボールの選択（bit 15:8）は**コアのポートの並び**に対するもので、v55r ではコアの「SCK のボール」= B3、
「SDAT のボール」= A3。したがって v55r では：

| slot 33 | A3 | B3 | 鳴るか |
|---|---|---|---|
| 0x0000（既定、b6v7） | SDAT | SCK | 鳴るはず（v55q + 0x0500 と同じ配線） |
| 0x0500（b6v5 / b6v6 の既定） | SCK | SDAT | 鳴らない（v55q + 0 と同じ） |

順に試す仕組み（`NETGD_B6_SWEEP=1`）の表は変えていない。各段のボールの並びは v55r の並びに対するもの。

## 3. 試験

- `fpga/amaranth/test_cdda.py` の `cdda_board_v55r`（新規）：6.0 の基板の配線（`BOARD_AICA`）で受ける受信モデルを、v55q / v55r のつなぎ方
  （`WRAP_V55Q` / `WRAP_V55R`）の後ろに置く。v55r + 0 と v55q + 0x0500 では AICA の SCK に 1 フレーム 64 回の立ち上がりがあり、FIFO の
  サンプルが復元できる。v55r + 0x0500 と v55q + 0 では AICA の SCK はデータ（立ち上がり 16 回以下）。ほかの 8 件、
  test_timing.py・test_top.py は変更なしで通る。
- `tb/tb_v55r.v`（Icarus、実コア）：v55q の tb の全部（SMC の推奨値ときつい値、グループ、DC_RSTn、H16、衝突、R14）+ slot 0 で B3 に
  SCK の速さ（256 ± 6 / 4 フレーム）・A3 は動かない（無音）、テスト音（0x0020）でデータが A3 に出て SCK は B3、0x0520 で SCK が A3 に戻る。
  v55q.v（入れ替えなし）をこの tb にかけると FAIL 7 行（変異の確認）。`-DLONG`（3 s、コアは stub）も TB PASS。

## 4. ビルド

Quartus II 13.0 SP1（ローカル、C:\altera\13.0sp1）。作業フォルダに `v55r.qpf` `v55r.qsf` `v55r.sdc` `v55r.v` `g1gate_p.v`、
`fpga/amaranth/out/OpenGDEMUCore.v`、`fpga/Quartus/ip/audio_pll/Audio_PLL.v` を置いて `quartus_sh --flow compile v55r`（v55q と同じ）。
レポートは tools/pinfind/out/v55r-local/（gitignore）。

- 4,175 / 4,608 LE（91 %、v55q は 4,139）、レジスタ 2,323、メモリ 102,400 bit、PLL 1。
- Slow setup：CLK_48_MHz +0.792 ns、入出力（n/a）+3.584 ns、CLK_11_2896_MHz +75.282 ns。Slow hold +0.499 ns（両クロック）。
  Fast setup +6.757 ns、Fast hold +0.215 ns。タイミング違反なし。Critical Warning は v55q と同じ 1 件（CDDA の FIFO の MIF の深さ）。
- `ep2c5gate.py --v55g --table ep2c5_v55s.csv`（fpga/v55p のブランチの tools/pinfind）：PASS。`.pin` は v55q の `.pin` と `CHIP "v55r"` の
  1 行以外同じ。
- `out/v55r/NETGD.BIT`（= v55r.rbf）：82,818 B、sha256 `e44dc0bb489e6d0c59668bd3119884772033db0b8096792c9089548b23caca83`、
  POSIX cksum 373,157,603、CRC-32 0xBD73A0C7、header bits 662,544、ff tail 82,771。

## 5. 組み合わせ

- v55r は **b6v7** 以降のファームと組む。`psload::b4::IMAGE` が v55r の長さ・cksum・CRC-32 なので、b6v7 は v55q の `NETGD.BIT` では起動しない
  （esc で何も駆動しない）。b6v4〜b6v6 は v55r では起動しない。g1gate_p の VERSION は両方 0x0002 なので、見分けるのはこの照合。
- 戻し方：**v55q + b6v6**（`NETGD.V5Q` として SD に残した v55q を `NETGD.BIT` に戻し、b6v6-d01 を書く）。
