# B8：BBA 経由で SD カードにファイルを書く（GDEMU 6.0 の b4、設計 A）― 設計・実装・実機試験の計画

2026-12-04、Opus。ブランチ `build/netgd-b4`。**ホスト試験・FPGA シミュ・ビルドまで。実機・probe-rs・SD カード（E:）には一切触れていない。**
親：`ag16k-b8-bba-update-plan.md`（R212、`0xE0` の副命令と `NETGD.OGF` のその場の上書き）。LOG R215。

根拠の印：**[コード]** リポジトリを読んで確認／**[試験]** ホスト試験・シミュで確認／**[測定]** 今回測った／**[推測]**。

---

## 0. 要約

1. v55r のコアには 2 台目の ATA デバイス（デバイス 1：書き込み FIFO 512 語、読み出し FIFO 1024 語、スロット 19 の PIO フロー制御）がすでにある **[コード]**（`fpga/amaranth/hw/OpenGDEMU.py`、`ide_device.py`）。b4 は今までデバイス 1 のコマンドを数えるだけで答えなかった。
2. 新しく、プライマリ（GD-ROM）への鍵つきの `E0 10` **ARM** のあいだだけ、デバイス 1 が **SD カード全体の ATA ディスク**として答える。DISARM・Dreamcast のリセット・無通信のタイムアウトで終わる。ARM が無ければ今までどおり（BIOS・ゲームは何も変わらない）。
3. Dreamcast 側は `tools/netgd-recv`（FatFs + KOS g1ata）。FAT もディレクトリもアプリが書く。MCU は FAT を書かない（範囲外のまま）。
4. 確かめるのは最後に 1 回：`E0 12` **VERIFY** で MCU がカードから直接読んだ CRC-32 を、ファイルの CRC と比べる（セクタごとの読み戻しはしない）。
5. MCU 側の許可リスト（`psload::sdw`）：MBR とパーティションの前の隙間、ボリュームのブートセクタとその控え、ボリュームの外、**いまマウントしているイメージのファイル**、`NETGD.OGF`、`NETGD.BIT` には書かせない。FAT・ディレクトリ・FSInfo・空き領域は書ける。
6. 製品は変えない：`NETGD_B4_SDW=1` の試験ビルドだけ（既定 0）。実機で確かめてから既定にするか決める。

## 1. ユーザーの決定（2026-12-04）

| 項目 | 決定 |
|------|------|
| 方式 | 設計 A：v55r のデバイス 1 を ARM のあいだだけ ATA ディスクにする |
| 確認 | 最後に 1 回の VERIFY（範囲の CRC）。セクタごとの読み戻しはしない |
| 許可リスト | 0〜パーティション開始、VBR と控え（FSInfo は可）、マウント中のイメージ、NETGD.OGF、NETGD.BIT を拒否。FAT・ディレクトリは可 |
| セッション | ARM 中のデバイス 1 の通信は活動（自動静止の LAST_RD を更新）、ボタンのディスク切替は止める、R214 の復帰リセット・SD 再初期化の前に CMD25 を閉じる、ディスクの読みと重ねない（1 本のループ） |
| 終わり | Dreamcast をリセットする（b4 は DC_RSTn・次の起動で読み直す。キャッシュした地図も捨てる） |
| 運び方 | まず dcload の `/pc/`（16 KiB ずつ）。Dreamcast 側は netgd-recv（FatFs + dev_kos.c、f_expand 相当）、ARM/DISARM/VERIFY、G1 バス保護の解除、b4 が ARM していないときに止まらない待ち |
| ビルド | `NETGD_B4_SDW=1` の別ビルド。製品の既定は 0（実機の OK まで） |
| 範囲外 | MCU による FAT の書き込み |

## 2. 副命令（`0xE0`、プライマリ）**[コード][試験]**

R212 の 03・0A〜0E、主ファームの 02・05〜09 の隣の空き番号 **10〜13** を使う。VERSION（`E0 03`）の機能バイト（5 バイト目）の **bit 5（0x20）** = `FEATURE_SDW`（bit 4 は R212 の OGFW）。

| CDB | 名前 | 内容 |
|-----|------|------|
| `E0 10 "NGSW" t_lo t_hi` | ARM | 許可リストを作り、デバイス 1 を開く。t = 無通信のタイムアウト（秒、0 = 120、10〜3600 に丸める）。もう ARM 中なら一度終えて作り直す |
| `E0 11 "NGSW"` | DISARM | デバイス 1 を閉じ、キャッシュを捨てる |
| `E0 12 lba(4) bytes(4) flags` | VERIFY | カードのセクタ lba から bytes バイトの CRC-32（MCU が SD から読む）。flags bit 0 = 前の VERIFY の続き（前の範囲の直後から、セクタ境界で終わっていた場合だけ）。1 回 16 MiB まで。データ入力 16 B：`"NGSV"`、CRC、途中の状態、バイト数 |
| `E0 13` | INFO | データ入力 48 B（`psload::sdw::Sess::info`）：`"NGSW"`、版、フラグ（armed / カード）、最後の拒否理由、最後の終わり方、カードのセクタ数、パーティション開始、ボリュームの終わり、書き込みコマンド数・セクタ数、読みセクタ数、拒否したコマンド数と最初の LBA、カードの誤り、ARM の回数、保護した領域の数、タイムアウトまでの残り秒 |

拒否はすべて CHECK 5/24/00（R212 と同じ）。理由は INFO の 6 バイト目（`psload::sdw::Why`）。

## 3. デバイス 1（`mcu/netgd/src/b4_sdw.rs`）**[コード]**

- 答えるコマンド：IDENTIFY（`NetGD SD`、シリアル `NETGD-SD`、ファーム `b4-sdw`、容量 = カードのセクタ数、LBA28 は 2^28−1 まで、LBA48、**DMA なし**、ワード 255 の整合性）、READ SECTORS(/EXT)、WRITE SECTORS(/EXT)、SET FEATURES・FLUSH CACHE(/EXT)・INITIALIZE DEVICE PARAMETERS は GOOD、それ以外は ABRT。CHS は ABRT、範囲外は IDNF。
- 読み：4 セクタずつ CMD18 で窓に読み、DMAC でデバイス 1 の読み出し FIFO（1024 語）に全部入れてから DRQ（読み出しフロー制御、バッチの間は BSY）。
- 書き：コマンド 1 つ = CMD25 1 つ（16 ビットのブロック数なので 65536 セクタの書き込みは ABRT）（`hsmci::write_multi_begin` / `feed` / `end`）。書き込みフロー制御をかけ、最初の DRQ は INTRQ なし。コアは各ブロックの 256 語目で BSY を上げる。FIFO にブロックが揃ったら**次のブロックの DRQ を先に上げて**から 256 語を取り出して SD に送る（FIFO 512 語に 2 ブロック。ホストが k+1 を書く間に k を SD へ）。最後に CMD12 とカードの busy を待ってから GOOD（INTRQ）。
- どの出口でも CMD25 は閉じる：成功は `end`、それ以外（新しいコマンド、リセット、ホストの 2 秒待ち、カードの誤り、停止）は `MultiWrite` の drop が HSMCI をリセットして CMD12 を送る。1 本のループなので、CMD25 が開いている間に GD-ROM の読み・R214 の SD 再初期化・CD-DA の読みは走らない。
- 許可リストに触れる書き込みはデータ相の前に ABRT（何も書かない）。KOS の g1ata は PIO の書き込みの誤りを返さないので、ツールは INFO の拒否数で見る。
- 状態の読み書きは番号つき（`status_word`、ack）。デバイス 1 では INTRQ の下がりを待たない（KOS は Alt Status を見る。次のコマンドの書き込みで INTRQ は下がる）。
- バスのガード（`b4_bus.rs`）：デバイス 1 のスロット（0x80〜）は ARM の間だけ読み書きできる。SDW でないビルドでは定数で消える。

## 4. 許可リスト（`psload::sdw::{Fixed, Prot, write_ok}`）**[試験]**

- 固定：`[0, part)`、`part`（VBR）、`part + BPB_BkBootSec`（控え、0xFFFF / 0 は無し）、ボリュームの終わり（`part + BPB_TotSec32`）より後、カードの終わりより後（IDNF）。
- ファイル：`NETGD.BIT`（起動時に地図にした領域）、`NETGD.OGF`（ルートを引き直してチェーンをたどる）、マウント中のイメージの全トラックファイル（CDI は 1 ファイル）。ARM のたびに FAT をたどって領域の表を作る。
- 表の置き場所：`NETGD.BIT` のセクタごとの CRC 表（162 語＝81 領域）。PS のロードの後は使わない（復帰リセットは起動からやり直すので作り直される）。RAM は増やさない。
- 表があふれる（保護するファイルが細切れすぎる）、FAT が読めない、チェーンが壊れている：ARM を断る（`ProtFull` / `ProtIo`）。

## 5. セッション **[コード]**

- ARM 中のデバイス 1 のコマンドと `E0 10〜13` は活動（タイムアウトを延ばし、`LAST_RD` を更新）。
- ボタンの短押しの切替と `52 81/82` の切替は ARM 中は断る（`PF b4 btn switch blocked`、CHECK）。長押しの静止は残す。
- DC_RSTn（`health` の数の変化）で終わる（end=3）。KOS g1ata の SRST などデバイス 1 の RESET_SEEN は消すだけ（セッションは続く）。
- 終わるとき：スロット 19 を戻し、デバイス 1 を閉じ、窓・音声の地図・トラックの地図を捨てる。b4 のマウント中のイメージは保護しているので書き換わらない。
- 停止（`run` が ab を返す）でも終える。R214 の tick 経路の復帰リセット（本体が固まった場合）は CMD25 が開いたままのことがありうる：次の起動の CMD0 でカードは戻る。書きかけのデータは電源断と同じ扱い（ツールの再開・VERIFY で分かる）**[推測]**。
- ARM で CD-DA の再生は止める（ポンプがカードを読むため）。ARM 中の CD_PLAY / 再開は CHECK で断り、ポンプも呼ばない（R216）。
- 取り出した 256 語は、コマンド番号とリセットを見直してから SD に送る（取り出し中に FIFO が消された場合は送らない、R216）。DC リセットは `srst` の中ですぐ見る。

## 6. Dreamcast 側（`tools/netgd-recv`）**[コード][試験]**

`README_ja.md` の「NetGD b4（GDEMU 6.0）での書き込み」。要点：G1 バス保護の解除 → VERSION → ARM（300 s）→ INFO で armed を確認（でなければデバイス 1 に触らない：KOS の `g1_ata_init` は待ちの上限が無い **[コード]** `kos/.../g1ata.c` `g1_ata_scan`）→ スレーブの BSY を 3 s だけ見る → 書く（FatFs、連続確保、直接書き、16 KiB の `/pc/` 読み）→ 各ファイルを VERIFY（8 MiB ずつ連鎖、連続でないファイルは G1 で読み戻し）→ INFO の拒否数 → アンマウント → DISARM → `NGD:RESET`、画面にリセットの指示。

制限：FAT・ディレクトリの書き込みは照合しない（G1 のビット化けは見えない）。実機では毎回 chkdsk。

## 7. 大きさ・RAM **[測定]**

`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4,resident`：

| ビルド | イメージ | .text | .data | .bss |
|--------|----------|-------|-------|------|
| 製品（SDW なし、変更前） | 102,400 B | 95,184 | 844 | 3,204 |
| 製品（SDW なし、変更後） | 102,400 B（コードは同じ。defmt の文字列番号の 23 バイトだけ違う） | 95,176 | 844 | 3,204 |
| `NETGD_B4_SDW=1`（R216 の修正後） | **113,152 B**（上限 114,176、残り 1,024 B） | 105,864 | 900 | 3,260 |

SRAM1 は変わらない（15,656 B）。SRAM0 の静的領域 +112 B（スタックの確保が 8,240 → 約 8,128 B）。R214 の実測（使用 最大 5,020 B）なら余りは約 3.1 KB。SDW の道で大きいフレームは作っていない（FAT の 512 B はスクラッチ、データは窓）。**実機のスタックの水位は未測定**（`PF b4 rec stk_used`）。

## 8. 試験 **[試験]**

- `common/psload/tests/sdw.rs` 12 件：副命令の解読と鍵、タイムアウトの丸め、LBA28/48 と範囲・CHS、IDENTIFY の語と整合性、固定の保護、チェーン → 領域、表あふれ、ARM / タイムアウト / リセット / 数の初期化、VERIFY の連鎖、INFO の配置、CMD25 をどのブロックで切っても VERIFY が不一致を見つける。
- `fpga/amaranth/test.py` `secondary_pio_write_pipelined`：デバイス 1 の 2 ブロックの PIO 書き込みを b4 と同じ順序で（ブロック 1 が FIFO に残ったまま次の DRQ）。両方の FIFO（既定・ag16k）で通る。
- `tools/netgd-recv/test/run_tests.py`：`TestSdw`（ARM → 書く → VERIFY → DISARM、ARM の拒否で何も書かない・デバイス 1 に触らない、バスのビット化けを VERIFY が見つけてイメージを見せない、中断と再開）、`TestSdwPowerLoss`（電源断の総当たり、速い方 83 か所）。全 59 件通過。

## 9. 実機試験の計画（P4、ユーザーの作業）

準備（どれもコミットしない）：

- ファーム：`tools/pinfind/out/NETGD-b8sdw2.OGF`（`NETGD_B4_SDW=1`、R216 のレビュー修正込み、詰めた 114,688 B、sha256 `671a1aedaad4a36b…`。b8sdw1 は使わない）。作り方（`mcu/netgd` で）：`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 NETGD_BUILD_TAG=b8sdw2 NETGD_B4_SDW=1 cargo build --release --no-default-features --features b4,resident` → `python tools/fwimage/fwimage.py --layout 16k seal <elf> -o <elf>` → `python tools/fwimage/fwimage.py --layout 16k build --elf <elf> --target 2e --format 3 --fill -o NETGD-b8sdw2.OGF`。入れ方は R212 の BBA 更新（`netgd-ogfput`）か、SD のルートの `NETGD.OGF` の置き換え（自動更新）。
- Dreamcast 側：`tools\netgd-recv\build.ps1 -BbaTools H:\DC\tools\dc-bba-tools` → `netgd-recv.elf`。電源断用：`-TestPauseAt N` → `netgd-recv-pause<N>.elf`。
- PC：`python tools\netgd-send\netgd-send.py prepare <image.gdi> --job <ドライブ>:\netgd\dc1 --name <フォルダ名>`、`dc-tool-ip -t 192.168.10.2 -c <ドライブ>:\ -x tools\netgd-recv\netgd-recv.elf`（dc-tool-ip はジョブフォルダと同じドライブで）、終わったら `netgd-send.py collect --job <ジョブフォルダ>`。

手順（**最初は捨ててよいカード、またはテスト用のフォルダだけ**）：

1. **T1 小さなファイル**：数 MB の GDI（例：gd_b0hello）を新しいフォルダに。RTT：`PF b4 sdw arm ok=true … runs=`、`PF b4 sdw w lba= n= … kbps=`（最初の 16 件）、`PF b4 sdw verify … ok=true crc=`、`PF b4 sdw end=1 … refused=0 io_err=0`、要約の `PF b4 sdw sum … wr_kbps= card_us= host_us=`。コンソール：`NGD:SDW arm`、`NGD:DONE 0001 ok`、`NGD:SDW end … refused=0 io_err=0`、`NGD:RESET`。Dreamcast をリセット → GDmenu に新しいフォルダが出て起動する。PC でカードを chkdsk（`chkdsk E:`、修正なし）、ファイルを元と比べる（`fc /b`）。
2. **T2 ARM なしは今までどおり**：製品と同じ使い方（GDmenu → ゲーム）を数分。`PF b4 x` に変化なし、デバイス 1 は数えるだけ（`C_NDEV1`）。
3. **T3 1 GB の GDI**：時間と速さ（`wr_kbps`、card / host の内訳、`/pc/` の読みの速さ）、VERIFY の時間。chkdsk、起動して遊ぶ。
4. **T4 電源断**：`netgd-recv-pause<N>.elf`（N は T1 の書き込み数の途中、例えばデータの途中・最後の確定の直前）で `NGD:PAUSE` が出たら電源を切る → 入れ直して b4 が普通に起動すること（マウント中のイメージ・`NETGD.BIT`・`NETGD.OGF` は無傷）→ 同じジョブを `resume` で再実行して完走、chkdsk。
5. **T5 許可リスト**：保護の確認はホスト試験のみ。実機では `NGD:SDW end … refused=0` を毎回見る。

だめな形：`PF b4 sdw arm ok=false why=5`（保護するファイルが細切れ：別のカードで）、`why=4`（FAT が読めない）、`NGD:ERROR session code=EFW`、`PF b4 sdw w … ok=false how=2`（カードの書き込み誤り）、ゲームの起動が変わる、`PF b4 stop`。

## 10. 未決・実機でしか分からないこと

- KOS g1ata の PIO の速さとデバイス 1 のフロー制御の実際の動き（シミュは通る）。`/pc/` の 16 KiB 読みの速さ。
- R214 の tick 経路の復帰リセットが CMD25 の途中に来たときのカードの振る舞い（CMD0 で戻る見込み）。
- FAT・ディレクトリの書き込みの照合（いまは無し）。必要なら VERIFY を 1 セクタずつ使う。
- SDW の約 10.5 KB を製品に入れると残りは 1 KB。既定にする前にログを減らすか決める。

## 11. 速さ（R217）**[コード][試験]**（実機は未測定）

### 11.1 T1 の分析（2026-12-04、1 MB の GDI、128 GB・32 KiB クラスタ）

| 区間 | 実測 | 原因 |
|------|------|------|
| マウント | 約 21 s（`fat_sectors=30477`、b4 の読み 57,608 セクタ ≒ 2 × FAT） | `ngfs.c` `scan_fat`：空き数を数えるため FAT 全体を 2 回読み（設計どおり）。b4 の読みは 1.65 MB/s **[測定]** |
| 書き込み | 約 28 s、37 KB/s。b4 側は 10 s あたり card 約 70 ms・host_us わずか | **`/pc/` の読み**：KOS の dcload ファイルには fstat が無く、newlib は FILE に BUFSIZ（1 KiB）のバッファを付ける。`fread` 16 KiB は 1 KiB の dcload 読み 16 回になり、dc-tool-ip の `send_data` は `-f` なしだと転送ごとに `PACKET_TIMEOUT/10`＝25 ms 待つ → 1 KiB / 27 ms ≒ 37 KB/s **[コード]** `dcload-ip/host-src/tool/dc-tool.c` `send_data`・`dc_read`。KOS g1ata の PIO（セクタごとに BSY 解除を待つだけ、語ごとの DRQ 確認は無い）は律速ではない |
| コマンド | `wr_cmds=195` / 2,166 セクタ | 16 KiB 読み = 32 セクタの書き込み + FatFs の FAT・ディレクトリの 1 セクタ書き |

INFO / チェックポイントは既に 8 MiB ごと（`ckp_bytes`）で、律速ではない。

### 11.2 変更（netgd-recv だけ。ファームは変えない）

1. **速いマウント**（`ngfs_mount_fast`、SD 書き込みセッションの既定、`fullscan.req` で従来どおり）：FSInfo が妥当なら空き数は見積もりとして使い、FAT を読まない。連続領域の表は確保のときに FSInfo の「次の空き」から 256 セクタずつ遅延して作り、見つかった時点で止める（境目のランはつなぐ、1 周して無ければ従来の判定）。見積もりが必要量 + 16 MiB + 1 GiB に満たないとき、確保途中の `NETGD.CKP` があるときは FAT を数えてから判定する。確保は今までどおり FAT そのものを見るので、FSInfo が間違っていても重ならない。claim は必要なセクタだけ読む（小さいファイルで 256 → 1 セクタ）。
2. **`/pc/` の読み**：stdio をやめ `open`/`read`。1 回 256 KiB＝dcload の転送 1 回。
3. **書き込みコマンド**：FNV 照合の無いセッションでは 1 コマンド 256 セクタ（LBA28 のセクタ数 0、b4 は 256 として扱う **[コード]** `psload::sdw`）。LBA48 で 1 コマンド 512 セクタ以上にもできるが、CMD25 の開閉は 256 セクタで 5% 未満と見て見送り。
4. **時間の内訳** `NGD:TIME`（セッション 1 行、put ごとに 1 行。`tools/netgd-recv/README_ja.md`）、`netgd-send prepare` の見積もり（`netgd_send/estimate.py`）、`collect` の「time: …」。

見送り：自前の PIO 書き込み（b4 は 2 ブロックの FIFO で PIO とカードを重ねるので、KOS の語ごとのループは律速でない）、G1 DMA（b4 の IDENTIFY は DMA なし）、`/pc/` 読みと書き込みの重ね合わせ（dcload の呼び出しも g1ata の待ちも CPU を占有するので、スレッドでは重ならない。重ねるなら残り約 20%）。

### 11.3 見積もり（`estimate.py`、128 GB カード）

| 対象 | マウント | 書き込み（src + crc + card） | VERIFY | 合計 | 以前 |
|------|---------|-------------------------------|--------|------|------|
| T1 1 MB・6 ファイル | 0.1 s | 約 1.5 s | 0.5 s | **約 5 s** | 49 s |
| 96〜100 MB | 0.1 s | 約 125 s（0.79 MiB/s。`-f` なら 0.94） | 約 47 s | **約 3 分**（`-f` 2 分 40 秒） | 約 47 分 |
| 1 GB | 0.1 s | 約 21 分 | 約 8 分 | **約 30 分**（`-f` 26 分） | 約 8 時間 |

律速はカードの CMD25（1.2 MB/s、b4 側）。`/pc/` は 256 KiB で約 3.5 MB/s（`-f` なしの 25 ms 込み）の見込み。

### 11.4 実機の測定計画（P4 の T3 の前に、ユーザーの作業）

ファームは b8sdw2 のまま（変更なし）。アプリ：`tools/netgd-recv/netgd-recv.elf`（`tools/pinfind/out/netgd-recv-r217.elf` と同じ）。

1. 試験用の大きい GDI（コミットしない）：`python tools\netgd-recv\test\make_big_gdi.py H:\DC\netgd-images\gd_b0hello H:\netgd-test\big96 --mib 96`
2. `python tools\netgd-send\netgd-send.py prepare H:\netgd-test\big96\disc.gdi --job H:\netgd\dc1 --slot 161`（見積もりが 2 行出る）
3. `H:\DC\tools\dc-bba-tools\scripts\dc_run.ps1 H:\OpenGDEmu-b4\tools\netgd-recv\netgd-recv.elf -PcRoot H:\ -Log <log>`（`-f` なし）
4. `python tools\netgd-send\netgd-send.py collect --job H:\netgd\dc1`（「time: …」）→ Dreamcast をリセット → GDmenu に 161、起動。PC で chkdsk、`fc /b`。
5. 同じジョブを `prepare … --mode overwrite`（または新しい `--slot 162`）で、`dc_run.ps1 … -Fast`（dc-tool-ip `-f`）でもう 1 回。
6. 比べたい場合：ジョブフォルダに `fullscan.req` を置いて 1 回（マウントの差）。

見る数字：`NGD:MOUNT … fat_sectors=0 … free_src=fsinfo`、`NGD:TIME session … mount_ms`、`NGD:TIME 0001` の `src_kibps`（期待 3,000 前後、`-f` で 6,000 以上）・`dev_kibps`（期待 1,100〜1,200）・`dev_cmds`（約 800 = 256 セクタずつ + FAT・ディレクトリ）・`verify_kibps`（約 2,100）・`ui_ms`・`ckp_n`（11）。RTT：`PF b4 sdw sum … wr_kbps= card_us= host_us=`。だめな形：`src_kibps` が数百（stdio のまま・dcload の再送）、`dev_kibps` が 1,200 より大きく下がる（PIO が律速 → 自前の PIO 書き込みを検討）、`NGD:ALLOC` の行が出る（遅延走査が全周した・FSInfo が使えない）。
