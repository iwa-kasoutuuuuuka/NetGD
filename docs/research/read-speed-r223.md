# R223 GD-ROM の読みを純正に近づける：時間の内訳、SD の先読み（`NETGD_B8_RD`）、実機 A/B の手順

- 担当：Fable（`feat/read-speed`、`build/netgd-b4` の 48a1e057 から）。実機は未確認（ユーザーの作業）。
- 関連：LOG R205〜R210・R223、`ag16k-b7-plan.md` §2.1、`common/psload/src/b7.rs`（`Rd`・`next_window`・`crc_in_push`）、`mcu/netgd/src/b4_srv.rs` `dma_inner`、`b4_card.rs` `win_prefetch`、`b4_bus.rs` `push_with`。

## 1. いまの内訳（b7v6、24 MHz、実機の記録）

元の記録：`tools/pinfind/out/r213-ct-rtt.txt`（2026-12-04、Crazy Taxi、`PF b4 rt`、32 セクタの読み 約 25 本。例：`us=33385 sd=16462 push=5562 wait=5933 crc=10913 crc_out=5248 other=180 nch=9`）。

1 本の読みは直列で、チャンク（4,080 語 = 8,160 B、FPGA の FIFO 4,096 語から 1 バースト引いた量）ごとに
「SD から窓へ → SMC + DMAC で FIFO へ → arm → ホストが空にするのを待つ（この間に CRC）→ DMA off → 次の SD」。

| 段 | 32 セクタの読み（ms） | 1 チャンクあたり（ms） | 1 セクタ（2,048 B の中身）あたり（µs） | 割合 |
|----|----|----|----|----|
| SD（CMD18、`sd`） | 16.4 | 1.82 | 513 | 49 % |
| 押し込み（SMC + DMAC、`push`） | 5.56 | 0.62 | 174 | 17 % |
| ホストの引き取り待ち（`wait`、CRC の片を含む） | 5.94 | 0.66 | 186 | 18 % |
| 待ちの外の CRC（`crc_out`） | 5.25 | 0.58 | 164 | 16 % |
| その他（arm・レジスタ、`other`） | 0.18 | 0.02 | 6 | 0.5 % |
| 合計 | 33.3（1,920 KiB/s） | 3.70 | 1,041 | |

- CRC は全部で 10.9 ms（0.33 µs/語 ≒ 32 サイクル/語、表は flash にあり待ちが入る）。待ちの中に入るのは約半分で、待ち（0.66 ms/チャンク）はほぼ全部 CRC で埋まっている。ホストの引き取りそのものは 8,160 B を 0.65 ms 以下（約 12.5 MB/s、b7v2 の記録と同じ）で、律速ではない。
- SD の 1.82 ms/チャンク：16 ブロック（8,192 B）は 4 ビット・24 MHz の線の上で 0.68 ms。**残り約 1.1 ms は CMD18 1 本の固定費**（カードの読み出し開始までの時間、CMD12、その後のビジー）。どの段かは今の記録（`ph_max` は最悪値だけ）では分からない。
- 2352 B のトラック（MvC2 など）：窓 5 セクタに CMD18 が 2 本（19 ブロック + 5 ブロック）。24 MHz の実測はまだ無い。固定費が同じなら SD は 1 チャンク約 2.4〜2.6 ms（1 セクタ約 0.63 ms）、ほかの段は同じ（推定、未測定）。
- 純正の 2,279 KiB/s は 16 セクタの PIO 読み 64 回の値（R119・R124）で、同じ条件ではない。8,160 B あたりにすると 3.50 ms。b7v6 の満杯のチャンクは 3.70 ms（大きな 1 本で約 9 割）。全体の平均（`PF b4 tp`、1,630〜1,727 KiB/s）が低いのは、GDmenu の 1ST_READ のようにホスト側の引き取りが遅い読み（`wait` が 2.3 s）が合計に入るため。

## 2. 案の評価

| 案 | 判断 | 理由 |
|----|------|------|
| SD の読みとホストの引き取りを重ねる（2 面の窓） | **採用（窓は 1 面のまま）** | チャンクは arm の時点で全部 FPGA の FIFO に入っている（押し込みの後にレベル = n を確かめている）。つまり 2 面目は FIFO そのもので、arm の直後から窓は空いている。RAM は増えない。重ねると引き取りの 0.66 ms が SD の 1.82 ms の下に隠れる |
| チャンクごとの CRC をやめる・後回しにする | **採用（スイッチで 2 通り）** | この CRC は何も守っていない：行き先は RTT の `PF b4 x crc=` と `PF b4 r`（`NETGD_B4_DIAG=1`）だけで、`psmodel --b4 --gdi` が手元の GDI と比べるための診断。ホストにもフラッシュの記録にも行かない。先読みをすると窓が上書きされるので、CRC は「押し込みの間」に動かす（v7）か、やめる（v7n） |
| FPGA に CRC を計算させる | 見送り | ビットストリーム（v55r）の変更になる。v7n で足りる |
| SD → SMC / FPGA へ直接 DMA | 見送り | 押し込みは 17 % だけ。2352 / 2336 B のトラックはヘッダを抜く必要があり、HSMCI の 32 ビット語と SMC の 16 ビット語のつなぎも要る。危険のわりに得が小さい |
| SD 48 MHz（CMD6、High-Speed） | 見送り（次の候補の 2 番目） | 縮むのは線の上の 0.68 → 0.34 ms だけ（v7n のチャンク 2.46 ms の約 14 %）。固定費 1.1 ms は残る。主ファームの `sd-highspeed` は `ide::loader_scratch` と `sdfast` に依存し、b4 に入れると照合の窓・戻し道で 2〜3 KB（残り 5 KB）。6.0 の SD の線は 24 MHz までしか確かめていない |
| CMD18 をもっと大きく | できない / 次の候補の 1 番目 | 1 本の大きさは窓（5 セクタ）と FIFO（4,080 語）で決まっていて、もう 1 チャンク 1 本（2048 B のトラック）。固定費を消すなら「CMD18 を開いたままチャンクをまたぐ」（HSMCI の無限長の読み + RDPROOF でクロックを止め、DMAC だけ掛け直す）。最大で 1 チャンク約 1 ms（v7n の約 4 割）だが、HSMCI の境界条件・断片化の切れ目・CD-DA の読みとの排他が要り、実機なしでは書けない。**先に `ph_sum` で固定費がどの段かを測る**（下の計測） |
| `b4_srv` のコマンドごとの固定費 | 変更なし | `other` は 0.5 %。32 セクタの読みは 8 チャンク + 128 語の小さな 9 チャンク目になる（端数）。v7 ではこの最後の SD 読みも前のチャンクの引き取りに重なる |
| BIOS / ゲームが使う DMA のバースト | 変更なし | Holly は 16 語のバーストで約 12.5 MB/s で引き取る。待ちは重ねた後は見えなくなる |

## 3. 実装：`NETGD_B8_RD`（ビルド時、`psload::b7::Rd`）

| 値 | 道 |
|----|----|
| 未指定 / `v6` | **今までどおり**（b7v5 / b7v6 の道。既定は変えていない。ログの `rd=` は今まで `v5` と出ていたものが `v6` になる） |
| `v7` | arm の直後に次のチャンクの窓を SD から読む（`card::win_prefetch`）。次があるチャンクの CRC は押し込みの 510 語の片ごとに DMAC が動いている間に計算（`bus::push_with`）。最後のチャンクは v6 と同じ（引き取りの間に 256 語ずつ）。CRC の値は同じ |
| `v7n` | `v7` で DMA 読みの CRC なし（`PF b4 x crc=` と `PF b4 r` の CRC は 0。`psmodel` は `rd=v7n` を見て GDI との照合を飛ばす） |

`NETGD_B7_RD=v4` は `v6` とだけ組み合わせられる（ほかはビルドエラー）。

変えていないこと（正しさを先に）：

- 押し込みは今までどおり DMA off の間だけ、押し込みの後のレベル = n の確認、空になったら DMA off、完了の出し方。**先読みの間 SMC には触らない**（CMD18 は DMAC ch1、押し込みは ch0 で、同時には動かない）。
- 先読みは速い道（`win_load`）だけ。失敗したら窓は空になり、ループの頭で今までどおり `win_load_rec`（DMA off、R214 の読み直し・再初期化）が読む。注入ビルド（`NETGD_B7_SDERR_N`）では、失敗させる番の読みは先読みせず `win_load_rec` に任せる。
- arm のまま FIFO が空の時間が先読みの残り（約 1.2 ms、遅いカードならその分）だけ延びる。この間 FPGA は DMARQ を下げて待つだけ（`ide_device.py`：レベルが 1 バースト未満なら要求しない）。v6 でも空を確かめる 2 回の読みの間は同じ状態。
- ホストの始動・停滞の時計（H_START / H_STALL）は先読みの終わりから数える（見ていない間のことで打ち切らない）。読み全体の上限（`h_max_ms`）は今までどおり。
- CD-DA：DMA のデータ相の間は元からポンプしない（`au_pump`）。先読みの `tick` も同じ `check()`。SD 書き込み（R215、デバイス 1）と ChainMap（R213、`gather` の中）は触っていない。PIO の読みも変えていない。
- 記録の語の意味が変わるもの（v7 / v7n だけ）：`R_FIRST_US`（最初の語が出るまで）と `R_DRAIN_MAX_US`（arm → 空）は先読みの時間を含む。`PF b4 rt` の `wait` は先読みを引いた残り、`sd` は先読みを含む全部、`crc_out` は 0（v7 の CRC は `push` の中）。

計測の追加（`NETGD_B4_DIAG=1` のビルドだけ）：`PF b4 sdt` の末尾に `c18=`（CMD18 の本数）`blk=`（ブロック数）`ph_sum=[前の NOTBUSY, データ, XFRDONE, CMD12]`（µs の合計）。`(ph_sum の合計 − blk × 42.7 µs) / c18` が CMD18 1 本の固定費で、どの段かも分かる。製品ビルドには入らない（静的領域も増えない）。

## 4. 見込み（実機未確認）

1 チャンク（2048 B のトラック、24 MHz、§1 の実測から）：

| 道 | 1 チャンク | 32 セクタの読み | Crazy Taxi 1ST_READ 717 セクタ |
|----|-----------|----------------|-------------------------------|
| v6（実測） | 3.70 ms | 33.3 ms（1,920 KiB/s） | 696 ms（2,061 KiB/s） |
| v7（見込み） | SD 1.82 + 押し込みと CRC 約 1.38 = 約 3.2 ms | 約 27.7 ms（約 2,310 KiB/s） | 約 600 ms（約 2,390 KiB/s） |
| v7n（見込み） | SD 1.82 + 押し込み 0.62 + 0.02 = 約 2.46 ms | 約 22.3 ms（約 2,870 KiB/s） | 約 465 ms（約 3,080 KiB/s） |

- v7 の押し込みが伸びるのは、CRC（170 µs/片）が DMAC（85 µs/片）の 2 倍かかるため。v7 は「先読みの道のデータが正しいこと」を `psmodel --gdi` で確かめるためのビルド、v7n が速さのためのビルド。
- v7n では SD が 1 チャンクの 74 % になる。次に効くのは CMD18 の固定費（§2）。
- 小さな読み（3 セクタ以下 = 1 チャンク）は v6 と同じ。4〜7 セクタは 2 チャンク目の SD だけ重なる。

## 5. 大きさ

`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4,resident`、上限 114,176 B。

| ビルド | 使用（詰め物の前） | イメージ | 残り | .text | .rodata |
|--------|------|----------|------|-------|---------|
| 変更前（48a1e057、製品） | 108,740 | 109,056 | 5,120 | 101,784 | 5,728 |
| **製品 `v6`（既定）** | 108,868 | **109,056** | 5,120 | 101,856 | 5,780 |
| 製品 `v7` | 109,348 | 109,568 | 4,608 | 102,312 | 5,800 |
| 製品 `v7n` | 108,932 | 109,056 | 5,120 | 101,880 | 5,800 |
| `NETGD_B4_DIAG=1 NETGD_B4_SDW=0` `v6` / `v7` / `v7n`（A/B 用） | 102,500 / 103,268 / 102,532 | 102,912 / 103,424 / 102,912 | 11,264 / 10,752 / 11,264 | — | — |
| `NETGD_B4_DIAG=1`（SDW あり）`v6` / `v7` / `v7n` | 113,348 / 114,148 / 113,412 | 113,664 / **114,176** / 113,664 | 512 / **0** / 512 | — | — |

既定（v6）の +128 B は起動の行の `rd=` と名前の関数。DIAG つきの +約 200 B は `PF b4 sdt` の `ph_sum`（`.bss` も DIAG のビルドだけ +24 B）。**DIAG + SDW + v7 は上限ちょうど（使用 114,148、空き 28 B）**なので、A/B は SDW なしで作る。

- RAM はどのビルドも同じ：`.data` 900、`.bss` 3,204、SRAM1 15,656 B（増減なし）。
- スタック：読みの道の関数（`xchg` に `dma_read` / `dma_inner` がインライン）の枠が 332 → 348 B（v7、+16 B）/ 340 B（v7n、+8 B）。先読みは `win_load` を直接呼ぶので、今までの最深（`win_rec` 228 B 経由）より浅い。実機の水位は `PF b4 rec stk_used=` で見る（R214 の実測の余り約 3 KB）。

## 6. 試験

- `common/psload`：`cargo test` 382 件（+4）、discimg 172 件。`tests/b7.rs` に 4 件：`rd_mode_parse`、`rd_next_window_cases`、`rd_pipeline_pushes_the_image_in_every_mode`（窓の模型で 1〜70・99・292・717 セクタの読みを v6 / v7 / v7n の順序で流し、押し込んだ語がイメージと一致、CRC が一括の値と一致（v7n は 0）、どのセクタもカードから 1 回だけ・読みの外は読まない、最初以外のチャンクは全部先読みから）、`rd_pipeline_failed_read_ahead_is_read_again`（どの読み込みが失敗しても、読み直しで同じ語）。
- `tools/pinfind`：unittest 211 件（skip 25）。`psmodel.py` `check_b4` は `rd=v7n` のログで DMA 読みの CRC の照合を飛ばし、INFO を 1 行出す。
- ビルド：`v6` / `v7` / `v7n` の製品、`NETGD_B4_DIAG=1 NETGD_B4_SDW=0` の 3 つ、`NETGD_B7_SDERR_N=7` + `v7`、`--features b4`（常駐部なし）+ `v7`、主ファームの `cargo check --release`。`NETGD_B7_RD=v4` + `v7` と `NETGD_B8_RD=v8` はビルドエラーになる。

## 7. 実機 A/B の手順（ユーザー向け）

用意したもの（コミットしない、`H:\OpenGDEmu-wt-speed\tools\pinfind\out\`）。どれも `NETGD_B4_DIAG=1 NETGD_B4_SDW=0`（`PF b4 rt` / `tp` / `sdt` を出すため。DIAG つきで SDW ありの v7 は上限ちょうどで余裕がない、§5。この 3 つは BBA の SD 書き込みが使えない）、フォルダ 01、NOP auto、RTT 4096：

| ファイル | `NETGD_B8_RD` | タグ | sha256（先頭） |
|----------|------|------|------|
| `NETGD-b8rd6.OGF` / `b8rd6-app.elf` | `v6`（基準） | `b8rd6` | a4be0f5e2522744a / c44b1f10fac84d7a |
| `NETGD-b8rd7.OGF` / `b8rd7-app.elf` | `v7` | `b8rd7` | 1337df70649e7af6 / a9e8079c823da437 |
| `NETGD-b8rd7n.OGF` / `b8rd7n-app.elf` | `v7n` | `b8rd7n` | f50202860049a157 / 3de0e25974d7772f |

OGF はどれも 114,688 B（`--fill`）、`fwimage.py inspect` は OK。

作り方（`mcu/netgd` で）：`NETGD_B4_DIAG=1 NETGD_B4_SDW=0 NETGD_B8_RD=<v6|v7|v7n> NETGD_BUILD_TAG=<tag> NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4,resident` → `python tools/fwimage/fwimage.py --layout 16k seal <elf> -o <tag>-app.elf` → `python tools/fwimage/fwimage.py --layout 16k build --elf <tag>-app.elf --target 2e --format 3 --fill -o NETGD-<tag>.OGF`。

入れ替えは今までどおり SD のルートの `NETGD.OGF` を置き換えて電源を入れる（自動更新、R211）。RTT はそれぞれの `<tag>-app.elf` で読む。SD カードとゲームは 3 回とも同じ。

各ビルドで同じ手順：

1. 電源投入 → GDmenu（01）。起動の行 `PF b4 v5 … tag=<tag> … rd=<v6|v7|v7n>` と `PF b4 b7 v5 rd=… sd_hz=24000000` を確かめる。
2. GDmenu から Crazy Taxi（16）を起動し、デモ / 1 プレイが始まるまで（約 2 分）。体感のロード時間も控える（ストップウォッチで「GDmenu で A を押す → タイトル画面」）。
3. できれば MvC2（17、2352 B のトラック）でも対戦が 1 回始まるまで。CD-DA のあるゲーム（R210 までに使ったもの）で音が途切れないこと。
4. RTT を保存（`tools/pinfind/out/r223-<tag>-rtt.txt`）。

見る行：

| 行 | 見るところ | v6 の今の値 | 合格 |
|----|-----------|-------------|------|
| `PF b4 rt … cnt=717` | `us`・`kibps`、`sd` / `push` / `wait` / `crc_out` | 696 ms・2,061 | v7 約 600 ms、v7n 約 465 ms（見込み） |
| `PF b4 rt … cnt=32` | 同じ | 31〜33 ms・1,920〜2,070 | v7 約 28 ms、v7n 約 22 ms |
| `PF b4 tp`（最後の 1 行） | `kibps`、`worst`、合計の内訳 | 1,630〜1,727 | v6 より上 |
| `PF b4 sdt` | `trips=0`、`c18=` `blk=` `ph_sum=[…]` | — | `trips=0`。`ph_sum` は次の一手（CMD18 の固定費）の材料 |
| `PF b4 sdm` | `fallback=0` | 0 | 0 |
| `PF b4 sum` の `c=[…]` | SD の誤り・押し込みの不足・ホスト側の打ち切り | — | v6 と同じ程度（NSDERR 0、NPUSHBAD 0） |
| `PF b4 rec stk_used=` | スタックの水位 | R214 の値 | 余り 2.5 KB 以上 |
| 止まり（`PF b4 hl` / ab） | — | なし | なし |

データの照合（v6 と v7。v7n は CRC を出さない）：`python tools/pinfind/psmodel.py --b4 <rtt> --gdi <PC 上の同じ GDI のフォルダ>` で「read … CRC-32 = the local GDI's sectors」が全部 PASS。**v7 で全部 PASS が、先読みの道が正しいデータを出している証拠**。v7n は同じ順序で CRC だけ無い。

判断：v7 が照合・安定とも問題なく、v7n が同じ手順で止まり・誤りなしなら、製品の既定を `v7n`（または診断を残すなら `v7`）にする。それまで既定は `v6` のまま。製品ビルドは DIAG なし・SDW ありで、v7 が 109,568 B、v7n が 109,056 B（§5）。

追加でできる試験（任意）：`NETGD_B7_SDERR_N=50 NETGD_B8_RD=v7`（+ `NETGD_B4_DIAG=1 NETGD_B4_SDW=0`）のビルドで R214 の T3 と同じ手順（`PF b4 rec sd fail` → `rec sd end ok=true`、ゲームは続く）。先読みの道と読み直しの組み合わせを見る。

> 2026-12-05 追記（R236）：既定は **v7n** に変わった（実機 H1〜H5 合格、R235）。この文書の「未指定 / 既定は v6」は当時の記述。v6 に戻すには `NETGD_B8_RD=v6`。
