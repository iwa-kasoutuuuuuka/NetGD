# まとめての実機試験（2026-12）：netgd-mgr の新版・v7n・netgd-menu・exe・VMU を 1 回で

- 書いた人：Opus（2026-12-05、LOG R234）。実機は使っていない。手順と PC 側のスクリプトだけ。
- 目的：実機の確認待ちの項目（R227・R229・R230・R231・R232、読みのモード v7n の判断メモ §7、VMU の試験）を、**1 回の座り作業**で、電源の入れ直しとファームの入れ替えをできるだけ少なくして片づける。
- PC 側のスクリプト：`tools/netgd/hwtest/hw-session.ps1`（手順・確認・記録）。成果物は `tools/netgd/hwtest/build-hwkit.ps1` が `H:\netgd-test\hwkit\` に作る（リポジトリの外、コミットしない）。
- 記録：`H:\netgd-test\hw-session-<日時>.txt`（全部）と `H:\netgd-test\hwkit\session\results.txt`（結果の行だけ、追記）。

## 状況（2026-12-06 更新）

| 項目 | 状況 |
|---|---|
| A0〜A6・A9・D・H1〜H5・C | **済み**（2026-12-05 夜、LOG R235）。H1〜H5 合格 → 既定を v7n に（R236） |
| C netgd-menu | R235 では「52 00 に答えない」→ R236/R237/R240 で直し → 2026-12-06 に一覧は OK、ただしゲームを選ぶと GDmenu に戻る（LOG R243、直しは R242） |
| R238 パイプラインの PUT | **済み**（2026-12-06、LOG R243）：512 MiB 815 KiB/s、フォルダ 180（GDmenu #33）に入れた |
| E VMU の書き込み・H7・H8 | 省略のまま（捨ててよい VMU・probe が無い） |
| R239 CMD18 の A/B、GUI の新しい機能、rstgrace | **未実施** → 次の手順書 `docs/research/hw-session-next.md`（スクリプト `tools/netgd/hwtest/hw-session-next.ps1`） |

この手順書（hw-session-2026-12）は役目を終えた。残りは hw-session-next.md で行う。`/NGHWTEST`（`PIPEBIG.BIN`・`PIPE2M.BIN`）がカードに残っている（次の手順書の G4 で、了承のあと消す）。

## 0. 先に知っておくこと

- **ファームの入れ替えは要らない見込み**。判断メモ §7 は「R225 の `NETGD-b8i-v7n.OGF`（タグ `b8i7n`、製品の設定）をそのまま使える」としていて、R226 でその b8i-v7n を SD の自動更新で入れたまま。R225 から今の `build/netgd-b4` までファームのコード（`mcu/` の b4・`common/`）は変わっていない（差は `pinfind.rs` の 1 行だけ、b4 には入らない）。A0 でカードの `NETGD.OGF` のハッシュを取り、b8i-v7n と同じならそのまま H1〜H5 をやる（B は何もしない）。違うときだけ B で netgd-ogfput を使う。
- キットの `NETGD-v7n.OGF`（今の `build/netgd-b4` で同じスイッチ・同じタグ `b8i7n` で作り直したもの）はイメージ 113,152 B（上限 114,176 B、残り 1,024 B）で b8i-v7n と同じ大きさ。バイトは違う：ファームに埋まるソースのパス（`H:\OpenGDEmu-wt-int\…` と `H:\OpenGDEmu-wt-hwprep\…`、panic の場所の文字列）の違いだけで、コードは同じ。だから b8i-v7n が入っていれば入れ直さない。
- netgd-mgr からは `NETGD.OGF` に書けない（R219 の保護）。ファームを変える道は **netgd-ogfput（dcload-ip）** か **PC で SD に置く** の 2 つだけ。
- このスクリプトが書くのは自分で作るフォルダだけ：`178`（新しい netgd-mgr）、`179`（cue の送信）、`/NGHWTEST`（速さの試験のファイル、最後に消す）。`01 150 0151 0152 160〜163 170 172〜177` と、A0 の時点であったフォルダには書かない・消さない。178 か 179 が既にあれば止まる（`-MgrSlot` / `-CueSlot` で番号を変える）。
- 試験のファイルは乱数の合成（`files\big-1024MiB.bin`・`rnd-2MiB.bin`）。ゲームのデータは A6（cue の送信）で**あなたの Redump の cue/bin** を使うだけで、キットには入れない。

## 1. 用意するもの

| もの | 備考 |
|---|---|
| Dreamcast + GDEMU 6.0（NetGD）+ BBA、PC と直結（PC は 192.168.10.1/24） | いつもの構成 |
| VMU 2 個 | A1 用（**捨ててよいもの**、E で書き込む）と、A2 に挿す 1 個（A2 は接触不良で見えない＝「答えない VMU」の役） |
| Redump の Crazy Taxi の `.cue`（と同じフォルダの `.bin` 3 本） | A6 で `-Cue` に渡す。177 に送ったのと同じものでよい |
| ストップウォッチ（スマホ） | A2・H1 |
| PC：キット `H:\netgd-test\hwkit\`（`MANIFEST.txt` の commit を確認） | 作り直し：`powershell -ExecutionPolicy Bypass -File tools\netgd\hwtest\build-hwkit.ps1` |

PowerShell 5.1 を 1 つ開いて、リポジトリの `tools\netgd\hwtest` で：

```powershell
.\hw-session.ps1 -Cue 'D:\...\Crazy Taxi (USA).cue'           # 全部を順に（止まったら -From <区切り> で続き）
.\hw-session.ps1 -List                                          # 区切りの一覧
```

スクリプトは区切りごとに **「ON THE DREAMCAST:」** で Dreamcast ですることを出し、Enter や y/n を待つ。途中で失敗したら止まって、続けるコマンド（`-From A3` など）を出す。dc-tool-ip は 1 つずつ（前のが残っていたら閉じてから）。

## 2. 順番と時間（合計 約 3.5〜4 時間、1 GiB のとき）

netgd-mgr の試験を**今のファームのまま**先に全部やり、ファームの確認（H）を最後にする。リセットは 5 回ほど、電源の入れ直しはファームを入れ替えるときだけ。

| 区切り | すること | 時間 | Dreamcast |
|---|---|---|---|
| A0 | 旧 netgd-mgr（176）で準備：info・空き・カードの一覧（題名、CD-DA のトラック、2352 B のトラック）・`NETGD.OGF` のハッシュ | 5 分 | GDmenu → 176。VMU は A1 だけ |
| A1 | 旧 netgd-mgr で PUT の速さ：2 MiB と 1 GiB | **約 40 分** | 何もしない |
| A2 | 新 netgd-mgr を 178 に `install-mgr` → 終了 → **A2 に VMU を挿して** 178 を起動（R227 の 2 秒の上限）→ `vmu ls a1` | 5 分 | A を押す → 赤い画面でリセット → A2 に VMU → GDmenu → 178、秒を数える |
| A3 | 新 netgd-mgr で PUT の速さ：同じ 2 MiB と 1 GiB（R231） | 約 20〜30 分 | 大きいファイルの最初に画面に `FIL path` が出ないか見る |
| A4 | 4 本を Dreamcast で CRC32 照合（`verify --crc32`）。`-ReadBack` なら 1 GiB を PC へ読み戻して SHA-256 比較 | 約 10 分（+20 分） | 何もしない |
| A5 | 古い PC のふり（R231 の 3）：400 MiB と 600 MiB の最初の範囲を `contig` なし・30 秒で | 2 分 | 何もしない |
| A9 | `/NGHWTEST` を消す | 1 分 | 何もしない |
| D | exe（R232）：`netgd.exe info`・`ls /`、`netgd-gui.exe` で接続 | 5 分 | 何もしない（PC の GUI を見る） |
| E | VMU の書き込み試験（任意、`vmu-write-test.ps1`） | 5 分 | 画面の指示で A / B / 何もしない |
| A6 | cue/bin をイメージ・ジョブで 179 へ（R230）、150 秒で PC を止める → **リセットして 178 を起動し直す** → 同じコマンドで続き（チェックポイントから）→ `verify /179` → 終了 → GDmenu から 179 を起動 | **約 35〜45 分** | リセット → 178、のちリセット → 179 |
| C | netgd-menu（R227）を dcload-ip から、A2 に VMU のまま | 5 分 | リセット → GDmenu → dcload-ip（44）→ 一覧が出るか → ゲームを 1 つ選ぶ |
| B | ファームの確認：A0 のハッシュが v7n なら何もしない。違えば netgd-ogfput で v7n（`-AllowFlash`、書き込み前レビューの後） | 0 分（書くなら 10 分） | 書くときだけ dcload-ip → A 長押し → 電源を入れ直す |
| H | H1〜H5（判断メモ §7）：Crazy Taxi・MvC2・CD-DA・細切れ / cue・リセットとボタン | 30〜40 分 | ゲームを遊ぶ |
| H8 | 任意：SD の読み誤りの注入ビルド（RTT があると判定できる） | 20 分 | dcload-ip で 2 回書き込み |

1 GiB の代わりに 512 MiB にすると A1・A3 で約 30 分短くなる（`build-hwkit.ps1 -BigMiB 512` で作り直す）。

## 3. 区切りごとの手順と合否

### A0 準備（旧 netgd-mgr、フォルダ 176）

1. 電源を入れ、GDmenu で **176**（今までの netgd-mgr）を選ぶ。VMU は A1 だけ、A2 は空。netgd-mgr の画面（IP 192.168.10.2）が出たら Enter。
2. スクリプトが info・df・`ls /` を取り、今あるフォルダを `session\existing.txt` に記録（以後このどれにも書かない）。
3. カードの一覧（読むだけ）：フォルダごとの種類・題名・高密度域の音声トラック（＝CD-DA を使うゲーム、H3 の候補）・2352 B のデータトラック（＝MvC2 の形、H2 の候補）。最後の行に候補の番号が出る。
4. `NETGD.OGF` を PC に読み、キットの OGF と比べる。`RESULT: A0 card NETGD.OGF = rollback-b8i-v7n.OGF`（または `NETGD-v7n.OGF`）なら今のファームは製品の v7n。

合格：info が答える、`image_types` に cue が無い（旧版）、`NETGD.OGF` が 114,688 B。

### A1 旧 netgd-mgr の PUT の速さ

- 2 MiB と 1 GiB を `/NGHWTEST/OLD2M.BIN`・`OLDBIG.BIN` に送り、時間を測る（`RESULT: PUT old ... KiB/s`）。今までの値は 2 MiB で約 635 KiB/s、1.1 GiB で約 445 KiB/s（R219・R228）。
- 合格：両方とも終わる（速さは比べるための記録）。

### A2 新 netgd-mgr を 178 に入れて、A2 に VMU を挿したまま起動

1. `install-mgr --slot 178`：Dreamcast に「フォルダに目印を付けるか」が出たら **A**。
2. `end` のあと画面が赤くなったら：**A2 に VMU を挿し**、A1 にも VMU を挿したまま **リセット** → GDmenu → **178**。A を押してから netgd-mgr の画面が出るまでの秒を数える。
3. スクリプトの問いに答える（画面が出たか、何秒か）。netgd-mgr が答えると `image_types` に cue があること（新版）を確かめ、`vmu ls a1`。
- 合格：**黒い画面で止まらず**、数秒（maple の待ちは最大 2 秒）で画面が出る。A1 の VMU が一覧に出る。A2 は出なくてよい。
- 不合格：画面が出ない（R227 が効いていない）→ 電源を切って A2 の VMU を抜き、178 を起動して先へ進み、結果を報告。

### A3 新 netgd-mgr の PUT の速さ（R231）

- 同じファイルを `NEW2M.BIN`・`NEWBIG.BIN` に。大きいファイルの最初の数秒、Dreamcast の画面に `FIL path` が出ないか見る（出ない＝連続の道）。最後に旧・新の表が出る。
- 合格：1 GiB が旧より速い（期待：少なくとも約 635 KiB/s）、2 MiB は旧とほぼ同じ、`FIL path` が出ない。
- 不合格の例：1 GiB が旧と同じくらい → 画面のログを写真に撮って報告。

### A4 読み戻し

- `verify --crc32`：Dreamcast がカードから読んで CRC32 を計算し、PC のファイルの CRC32 と比べる（4 本）。`-ReadBack` を付けたときは 1 GiB を PC に読み戻して SHA-256 も比べる（GET の速さも記録）。
- 合格：4 本とも `verify OK`。

### A5 古い PC の互換（R231 の 3）

- `hwkit_util.py firstrange`：R231 より前の PC と同じく `contig` なし・30 秒の待ちで、400 MiB と 600 MiB の PUT の**最初の 16 KiB だけ**を送り、答えまでの秒を記録（残りは送らない、半端なアップロードは次の操作で netgd-mgr が捨て、A9 でフォルダごと消える）。
- 合格：どちらも 30 秒以内に答える（400 MiB は連続の確保、600 MiB は 512 MiB の上限を超えて FIL の道）。

### A9 後片づけ

- `/NGHWTEST` を消す（スクリプトが作ったものだけ）。

### D exe（R232）

- `netgd.exe info`・`netgd.exe ls /`（キットの `exe\netgd\`）。続いて `netgd-gui.exe` が開くので、接続（ホスト 192.168.10.2）して SD の木・空き・VMU を見て、閉じる。
- 合格：exe が両方とも終了 0、GUI がつながって表示する。

### E VMU の書き込み試験（任意）

- **捨ててよい VMU を A1 に**。`vmu-write-test.ps1 -Slot a1` をそのまま呼ぶ（B・60 秒待ち・A・削除・書き戻し・バイト一致）。手順と画面は `tools/netgd/README_ja.md` の VMU の節。
- 合格：`ALL STEPS PASSED`。

### A6 cue/bin のイメージ・ジョブ（R230）

1. `send <cue> --slot 179 --mode new` を始め、150 秒（約 60〜70 MiB）で PC 側を止める。
2. **リセット** → GDmenu → **178**（netgd-mgr を起動し直す。ジョブはカードのチェックポイント `NETGD.CKP` から続くはず）。
3. `send <cue> --slot 179 --mode resume`（`--json`）：結果に `"resumed": true`、最後まで送って確定。
4. `verify /179`（`NETGD.MF` で全ファイル）、`ls -l /179` に `DISC.CUE`。
5. `end` → 赤い画面で**リセット** → GDmenu に 179（CRAZY TAXI）→ 選んでタイトル画面まで。
- 合格：続きから再開（`"resumed": true`、再開後の時間が全体の送信より短い）、verify OK、GDmenu から起動。
- メモ：今のファームが v7n なら、これは H4 の cue/bin の確認も兼ねる。

### C netgd-menu（R227）を dcload-ip から

1. A2 に VMU を挿したまま **リセット** → GDmenu → **dcload-ip（44）**。dcload-ip の画面が出たら Enter。
2. スクリプトが別の窓で `dc_run.ps1 netgd-menu.elf` を走らせる。約 10 秒以内にゲームの一覧が出るか。
3. 一覧から何か 1 つ（例：174）を選んで起動するか。答えたら dc-tool-ip はスクリプトが止める。
- 合格：一覧が出る（A2 の VMU で止まらない）。起動は参考（dcload から起動したときの `52 82` と BIOS への引き渡し）。
- フォルダ 01 は入れ替えない（dcload で走らせるだけ）。

### B ファーム（v7n）

- A0 のハッシュがキットの `NETGD-v7n.OGF` か `rollback-b8i-v7n.OGF` と同じなら **何もしない**（`RESULT: B firmware is already the product v7n build`）。
- 違うとき（`-AllowFlash` を付けて、書き込み前のレビューの後）：リセット → dcload-ip（44）→ スクリプトが `netgd-ogfput-v7n.elf` を送る → 書いて照合 → 確認の画面で **A（か START）を長押し** →「Installed」（約 3 秒）→ **電源を切って入れ直す**（更新の要求は電源投入ごとに 1 回）。
- カードの `NETGD.OGF` が 114,688 B でないと netgd-ogfput は使えない（§4 の SD の道）。

### H 読みのモード v7n の確認（判断メモ §7 の H1〜H5）

| # | すること | 合格 |
|---|---|---|
| H1 | GDmenu → Crazy Taxi（普通のコピー。A0 の一覧で題名を確かめる）。A からタイトルまでをストップウォッチで。デモか 1 プレイで約 10 分 | 止まりなし。参考：DIAG の測りでは 1ST_READ が v6 より約 3 割短い |
| H2 | MvC2（A0 の「HD 2352」の候補）で対戦 1 回 | 止まり・絵の崩れなし |
| H3 | CD-DA のあるゲーム（A0 の「HD audio trk」の候補）で音楽の鳴る場面を数分 | 音の途切れ・ずれなし |
| H4 | 0151（細切れの Crazy Taxi）、174・177（cue/bin）、（A6 をやったら 179）をそれぞれタイトルまで | 全部タイトルまで |
| H5 | ゲーム中のリセット数回、GDEMU のボタンの短い押し 1 回（次のディスク）、リセットで GDmenu へ戻る | 今までどおり |

- H6（製品の設定での SD 書き込みと verify）は、ファームが v7n なら A1〜A6 で済んでいる。
- H7（RTT の `stk_used`・`fallback=0`・`NSDERR 0`）は probe をつないでいるときだけ。このスクリプトは RTT を読まない。
- **H1〜H5 が全部合格なら、既定を `v7n` にしてよい**（判断メモ §8 の 2）。どれか不合格なら v6 に戻して（§4）、症状を報告。

### H8（任意）SD の読み誤りの注入

- キットの `NETGD-h8-sderr50.OGF`（`NETGD_B7_SDERR_N=50 NETGD_B8_RD=v7n NETGD_B4_DIAG=1 NETGD_B4_SDW=0`、イメージ 108,032 B）を netgd-ogfput で入れ、Crazy Taxi を約 5 分（短い止まりは注入のせい、そのあと CMD17 で遅くなるのは設計どおり）、終わったら v7n を netgd-ogfput で戻す。
- 合格：ゲームが止まったままにならない。本当の判定は RTT の `rec sd fail … inj=true` → `rec sd end ok=true`。RTT が無ければ「止まらない」だけの確認。
- このビルドは SDW なしなので、入れている間は netgd-mgr の書き込みができない（ファームの更新 netgd-ogfput は使える）。

## 4. 戻し方（ロールバック）

キットの `fw\` に今までのファームの写しがある：`rollback-b8i-v7n.OGF`（いまのはず）、`rollback-b8i-v6.OGF`（R226 で製品の設定で Crazy Taxi まで確認）、`rollback-b7v14.OGF`（その前の製品、長く使ったもの）。

1. **BBA（いつもの道）**：`.\hw-session.ps1 -Section R -AllowFlash` → 番号を選ぶ（1 = b8i-v6、2 = b7v14、3 = b8i-v7n）→ リセット → dcload-ip（44）→ 確認の画面で A 長押し → 電源を入れ直す。手で：`dc_run.ps1 H:\netgd-test\hwkit\ogfput\netgd-ogfput-rollback-b8i-v6.elf -PcRoot H:\`。
2. **SD（BBA が使えないとき）**：SD を PC に挿し、`rollback-b8i-v6.OGF` を **ルートの `NETGD.OGF` に上書き**して戻し、電源を入れる（常駐部が数秒で書く）。
3. **本体が起動しないとき**：2 と同じく正しい `NETGD.OGF` を置いて電源を入れる。ボタンを押したまま電源を入れても常駐部が書き直す（README §6）。
- netgd-mgr の新版に問題があれば、176（旧版）をそのまま使う。178 は目印つきなので、消すなら `netgd install-mgr --untag /178`（A）→ `netgd rm -r /178`。

## 5. 報告してほしいこと

- `H:\netgd-test\hwkit\session\results.txt`（と、止まったときはログのファイル）。
- A2・C で画面が出るまでの秒、A3 で `FIL path` が出たか、H1 の秒、H2〜H5 の様子。
- 不合格の項目では、テレビの写真と、そのときしたこと。

## 6. 開いている問い

1. A6 に使う Redump の `.cue` の場所（スクリプトの `-Cue`）。
2. H1・H4 の「普通の」Crazy Taxi と、H2 の MvC2、H3 の CD-DA のゲームのフォルダ番号（A0 の一覧から決める。以前の計画では 16 = Crazy Taxi、17 = MvC2 だった）。
3. H7 / H8 のために probe（RTT）をつなぐか。つながないなら H8 は省いてよい。
4. 1 GiB で測るか 512 MiB にするか（A1・A3 の時間）。
5. 試験のあと 178（新 netgd-mgr）と 179（cue の Crazy Taxi）を残すか。
