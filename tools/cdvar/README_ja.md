# cdvar：CD_READ のいろいろな読み方を実機で確かめる（LOG R224）

NetGD（b4 ファーム）に入れた CD_READ の読み方（17 セクタ以上の PIO、MSF 指定、生セクタ 2,352 B、ヘッダ・サブヘッダ、
Mode 2 Form 2 の 2,324 B、プリギャップからの読み、CD_READ2）を、合成イメージに対して 1 つずつ送り、
返ってきたバイト数と CRC-32（断られる読みはセンス）を期待値と比べる KallistiOS のプログラム。dcload-ip で動かす。

- 送るのは CD_READ（0x30）・CD_READ2（0x31）・TEST UNIT READY・REQ_ERROR と、イメージを替える `52 82 n` だけ（書き込みはしない）。
- 期待値は `cases.h`（57 件）。`tools/mksdcard/cdvar_cases.py` がイメージの生成器から計算したもので、ファームの実装とは別に
  仕様（GD-ROM のパケットの形式と純正 GDEMU 6.0 の記録）から書いてある。
- 転送は gdprobe の `gdraw.c` をそのまま使う（PIO はバイト数の上限 0x800、DMA は期待するバイト数ちょうどを G1 DMA に組む）。

## 用意（PC）

1. イメージを作る（合計約 4.4 MB、中身はすべてこのツールの生成物）：

   ```
   python tools\mksdcard\mksdcard.py <出力フォルダ> --set cdvar --dirs 170,171
   ```

   `--dirs` は SD に置くフォルダの番号（既定は 20,21）。**番号を変えても中身は同じ**（`cases.h` はそのまま使える）。
   - 1 つ目（イメージ 20、GDI）：トラック 1 データ（2,352 B 格納）、2 音声、3 データ（2,352 B、IP.BIN）、4 データ（**2,048 B 格納**）。
   - 2 つ目（イメージ 21、CDI）：セッション 1 音声、セッション 2 は 2,336 B 格納の Mode 2。トラックの 64〜95 番目のセクタが **Form 2**、
     ほかは Form 1、末尾に mkdcdisc と同じ Form 2 の postgap 2 セクタ。
2. できた 2 つのフォルダを SD のルートにコピーし、GDmenu の一覧を作り直す（いつもの手順）。
3. 一覧での位置（1 始まり。GDmenu 自身が 1）を控える。`52 82 n` の n は**一覧の n 番目**で、フォルダが 01 から欠番なく並んでいれば
   フォルダ番号と同じ。dcload-ip の位置（戻り先）も控える。

## ビルドと実行

DreamSDK のシェルで `make GDI=<n> CDI=<n> RET=<n>`（`GDI`・`CDI` = 上の位置、0 ならそのイメージを飛ばす。`RET` = 終わったあとに
マウントする位置、0 なら替えたまま）。`dc_auto` で一度に（PowerShell 5.1、1 回に 1 本だけ）：

```
cd <Dreamcast-Dev-Tools-for-BBA>; powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\dc_auto.ps1 -Elf <このリポジトリ>\tools\cdvar\cdvar.elf -BuildDir <このリポジトリ>\tools\cdvar -Build "make GDI=170 CDI=171 RET=2"
```

実機（GDEMU 6.0、統合版 b8i-v7n）では 57 件すべて PASS（LOG R226）。所要は 1 分足らずの見込み（実機の時間の記録は無い）。プログラムは終わると dcload に戻る。

## 出力の読み方

形の例（`us`・`ms`・`ext` の数値は説明用で、実機の値ではない）：

```
CV_START cases=57 gdi=170 cdi=171 ret=2 stock=0 bus: ...
CV_MOUNT n=170 ready ms=412
CV_IDENT img=20 ok
CV G_RAW_DMA_7       img=20 dma cdb=301000b06600000000000700 rc=ok len=16464 crc=73e3ec05 sense=000000 us=21840 ext=16480 left=0 done=1 drq=0 PASS
CV G_GAP             img=20 pio cdb=3020005b2000000000000100 rc=check len=0 crc=00000000 sense=052100 us=1410 PASS
...
CV_SUMMARY pass=57 fail=0 skipped=0 not_run=0 ALL PASS
```

**送る順**：3 回に分けて回る（イメージの切替は最大 6 回）。1 回目 = 下の 2 回目・3 回目以外の全部、2 回目 = 新しい形の DMA で 32 B の倍数のもの（`G_HEAD_DATA_DMA`・`C_F2_DMA`・`C_M2_2336_DMA`）、3 回目 = **末尾を 0 で埋める DMA**（`G_RAW_DMA_1`・`G_RAW_DMA_7`・`C_ANY_F2_DMA`・`C_HEAD_SUBH_DMA`）。ドライブが止まるとしたら最後の組なので、止まってもほかの結果は全部出ている。

- `PASS`：バイト数と CRC が期待どおり（断られる読みはセンスが期待どおり）。`FAIL want ...` に期待値が出る。
- DMA の行の `ext` は G1 DMA が書いた範囲の終わり（32 B 単位なので `len` を 32 の倍数に切り上げた値まで）、`left` は終了後に読み返した G1 DMA の長さレジスタ（実機では組んだ長さがそのまま読める。残りではない）、
  `drq=1` はドライブ側にバイトが残ったことを表す。
- `CV_IDENT ... not the cdvar image`：その位置にあるのが cdvar のイメージではない（`GDI=`・`CDI=` を見直す）。その組は `skipped` になる。
- `CV_ABORT`：ドライブが応答しなくなった。続けて `CV_RAN_OK`（そこまでに通った件名）・`CV_STOPPED_AT`（止まった件名）・`CV_NOT_RUN`（送っていない件名）が出て、`CV_SUMMARY ... ABORTED` で終わる。失敗があれば `CV_FAILED` に件名が並ぶ。**電源を入れ直してから**次を試す（RTT があれば `PF b4 x` の最後の行と `PF b4 stop` を控える）。

## 件名の意味（`cases.h` の順）

| 件名 | 中身 |
|------|------|
| `G_PLAIN_*`・`G_DMA_64`・`C_PLAIN_16`・`C_DMA_32` | 今までも読めた形（基準） |
| `G_PIO_17`・`_64`・`_200`、`C_PIO_32` | **PIO の 17 セクタ以上** |
| `G_MSF_*`、`C_MSF` | **MSF 指定**（バイト 1 の bit 0） |
| `G_READ2` | **CD_READ2（0x31）** |
| `G_RAW_*`、`C_RAW_*` | **生セクタ 2,352 B**（`0x10`）。DMA の 1・7 セクタは 32 B の倍数でない長さ |
| `G_HEAD_*`、`G_2048_HEAD_DATA` | ヘッダ 4 B、ヘッダ + データ 2,052 B（2,048 B 格納のトラックはヘッダを作って返す） |
| `G_AUD_*`、`C_AUD` | 音声トラックのセクタ（2,352 B） |
| `C_ANY_F2_*`、`C_F2_*`、`C_POSTGAP` | **Form 2 の 2,324 B**（型なし `0x20`・Form 2 指定 `0x2A`） |
| `C_SUBH_*`、`C_ALL_F1`、`C_HEAD_SUBH*`、`C_M2_*` | サブヘッダ 8 B、サブヘッダ + データ、ヘッダ + サブヘッダ + データ、型 3（Mode 2）の 2,336 / 2,340 B |
| `G_PRE_*`、`C_PRE_*` | **プリギャップからの読み**（0 のセクタのあとにトラック） |
| `G_SUBH_M1`・`G_FORM1_M1`・`G_AUD_M1`・`G_2048_RAW`・`G_GAP`・`C_MODE1`・`C_HEAD_DATA` | 断られる読み（5/24/00・5/64/00・5/21/00） |

## `NETGD_CDRD_PAD=0` のファーム（`NETGD-r224cd2p0.OGF`）

32 B の倍数でない DMA を 5/24/00 で断る予備のビルド。3 回目の 4 件は `rc=check sense=052400` で `FAIL` になるのが正しい（ほかの 53 件は同じ期待値）。

## 純正 GDEMU で使うとき

`make ... STOCK=1` で、純正で測ったことのある種類の読みだけを送る（`cases.h` の最後の欄が 0 のもの）。純正は変わった読みで 2 度
固まったことがある（LOG R176・R183）。測ったことのない読み（MSF・CD_READ2・ヘッダ / サブヘッダ・型 3・Form 2 指定）を純正に
送るのは、固まっても構わないときだけにする。

## ファイル

| ファイル | 役目 |
|----------|------|
| `main.c` | 本体（KOS）。イメージの切替、照合、出力 |
| `cases.h` | 期待値（生成物。`python tools\mksdcard\cdvar_cases.py <マニフェスト> -o tools\cdvar\cases.h`） |
| `Makefile` | `../gdprobe/gdraw.c`・`hash.c` と一緒にビルド |

ホストでの確認：`python tools\mksdcard\tests\test_cdvar.py`（イメージ、期待値、`cases.h` が生成器と一致すること、ファームと同じ
純粋ロジック `common/psload` `examples/cdvar_sim` が 57 件すべてで期待値と同じバイト列を作ること）。
