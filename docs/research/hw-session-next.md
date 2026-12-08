# 次の実機試験：rstgrace・netgd-menu の起動とリセット・GUI・CMD18 の A/B・最後のファーム

- 書いた人：Opus（2026-12-06、LOG R243 の続き）。実機は使っていない。手順と PC 側のスクリプトだけ。
- 前回：2026-12-06（LOG R243「HW session 2026-12-06」）。R238 のパイプラインの netgd-mgr をフォルダ 180（GDmenu **#33**、12-08 にフォルダ 18 を足したので今は **#34**）に入れた。netgd-menu でゲームを選ぶと GDmenu に戻る（KOS のハンドオフの DC_RSTn で reset_goto が働く）→ LOG R242（`fix/rst-grace`、7b478cbb で `build/netgd-b4` に入った）で直した：`52 82` のあと 8 s の中の最初の DC_RSTn では reset_goto をしない。
- PC 側のスクリプト：`tools/netgd/hwtest/hw-session-next.ps1`（PowerShell 5.1）。区切りごとに **ON THE DREAMCAST:**（Dreamcast ですること）と **THE TV MUST SHOW:**（テレビに出るはずのもの）を出し、Enter・y/n・番号・ストップウォッチ（Enter 2 回）を待つ。止まったら続けるコマンドを出す。
- 記録：`H:\netgd-test\hw-next-<日時>.txt`（全部）。状態と結果は **P0 ごとのフォルダ** `H:\netgd-test\hwkit\session-next\<P0 の日時>\`（`results.txt`、CMD18 の時間 `cmd18.csv`、カードの一覧 `p0-root.json`・`g3-before.json` など）。`session-next\current.txt` が最後の P0 を指し、ほかの区切りはそのフォルダで続ける（別のものは `-SessionId <日時>`）。結果の行は `session-next\results-all.txt` にも足す。

## 0. 先に知っておくこと

- **書き込みは `-AllowFlash` を付けたときだけ**。ファームの書き込み（a・d・最後のファーム・戻し）の前に、いつもどおり Sonnet の書き込み前レビューを済ませておく（memory の NetGD autonomy：試験 ELF の書き込みは事前に了承済み、レビューが先）。
- ファームを入れる道は 2 つだけ：**netgd-ogfput（dcload-ip、`dc_run.ps1`）** と **GUI のファームウェア更新**（中で同じ netgd-ogfput を使う）。どちらも SD の `NETGD.OGF` の中身を書き換え、確認の画面で **A を長押し**すると入る。そのあと**電源を切って入れ直す**。
- netgd-mgr から `NETGD.OGF` には書けない（R219 の保護）。
- このスクリプトがカードに書くのは**番号の整理の試験用フォルダ**（既定 `900`・`905`、移す先 `903`）だけ。中身は小さいテキスト 1 つ（`NGRNTEST.TXT`、ディスクのイメージなし → GDmenu の位置は 1 つも動かない）。P0 の時点で 900 以上の番号フォルダがあれば止まる（`-RnFolders` / `-RnTarget` で変える）。G0 はその場でカードの一覧を読み直して同じ守りをもう一度決め（P0 の状態がこの座り作業のもの＝12 時間以内でなければ止まる）、G4 はフォルダの中身が `NGRNTEST.TXT` だけのときだけ消す。前の座り作業で残った試験用フォルダは `-SessionId <その日時> -Section G4` で消す。
- ファームを書く前に、OGF の sha256 をスクリプトの期待の値（§1 の表と同じ）と比べ、違えば書かない。
- 消すのは `/NGHWTEST`（12-06 の試験ファイル `PIPEBIG.BIN`・`PIPE2M.BIN`）と試験用フォルダだけ。どちらも**その場で `DELETE` と打ったときだけ**。
- dc-tool-ip は 1 つずつ。スクリプトは残っている dc-tool-ip を見つけると、止めてよいか聞く。
- CMD18 の注入ビルド（inj2-old・inj2）は SDW なし：入れている間は netgd-mgr でカードを読み書きできない（ファームの更新は使える）。だから GUI（c）は CMD18（d）の**前**にやる。

## 1. キット（2026-12-06 12:55 の sha256）

`H:\netgd-test\hwkit\`（リポジトリの外）。rstgrace の 2 つは LOG R242 のビルド（sha256 は R242 に書いてあるものと同じ）。スクリプトは書く前に OGF の sha256 を期待の値（スクリプトの `$FwKit`、rstgrace は `-RstgraceSha256` で変えられる）と比べ、違えば書かない。netgd-ogfput の ELF はどれも、読む OGF のパス（`/pc/netgd-test/hwkit/fw/…`）が埋め込まれている。スクリプトは書く前に、ELF の中のパスがその OGF を指しているかを確かめる。

| ファイル | 大きさ | sha256 | 状態 |
|---|---:|---|---|
| `fw\NETGD-rstgrace.OGF` | 114,688 | `553a60179f05a6a9e08b0b68062617d9886d035b51d756d2bac007c1d3069c53` | 有り（LOG R242 のビルド） |
| `ogfput\netgd-ogfput-rstgrace.elf` | 2,459,472 | `7140e8b594d8b3fe75c765ee7d1e4cb6db60904c44c8d46ef9f4de169ec99af6` | 有り（`/pc/netgd-test/hwkit/fw/NETGD-rstgrace.OGF` を読む） |
| `fw\NETGD-cmd18-inj2-old.OGF` | 114,688 | `efd2735344800ae82938fc52232aca39e90369f40ae822f05cb67a9731545e7e` | 有り（R239 の A） |
| `fw\NETGD-cmd18-inj2.OGF` | 114,688 | `e00684b064db59317c663e5201cb6beed7a79f76d741c1a3300ae88dc3aa6b03` | 有り（R239 の B） |
| `fw\NETGD-cmd18.OGF` | 114,688 | `0d28416e9b80c7711dc3c2b923a603895a355bfc258775596f8825956d882553` | 有り（R239 の C、製品の設定） |
| `fw\NETGD-cmd18-inj50.OGF` | 114,688 | `b6a58284bda397e7762590eed2ce89cdc273d8c069b0c955176536e2d8dce781` | 有り（任意、今回の手順では使わない） |
| `ogfput\netgd-ogfput-cmd18-inj2-old.elf` | 2,459,472 | `eaec072b9887472d3e303921b67c147f0e8b2b4fe33dd21c9a9a005027125801` | 有り |
| `ogfput\netgd-ogfput-cmd18-inj2.elf` | 2,459,472 | `27497a05c75580115774f6bfa8e1c1115aadd5e830f874b01fe7ce4ec26604ea` | 有り |
| `ogfput\netgd-ogfput-cmd18.elf` | 2,459,472 | `33fc24820ed3de951a9690e554b5676adad2f1c96524ea6dd1a3e72e0afdbe3e` | 有り |
| `ogfput\netgd-ogfput-cmd18-inj50.elf` | 2,459,472 | `074fdb1d169feaab4ebf99ed8df5a45c809acd4674dfc0c52c943f82a87bf129` | 有り（任意） |
| `fw\rollback-b8i-v7n.OGF` | 114,688 | `b2276f84e8c3660973c593a994dedd1738dd5275cec702c31a7b7234238f1973` | 有り（R225/R226 の製品 v7n、H1〜H5 合格） |
| `fw\rollback-b8i-v6.OGF` | 114,688 | `74b01fb2441dd85c372fde43672a82032333e302cf4f9f10cda7422469fa8e21` | 有り |
| `fw\rollback-b7v14.OGF` | 114,688 | `e352aad1f5b5eeeb0055e216fcf25847dc2c5f079b01e105cfe569cb221690a4` | 有り |
| `fw\NETGD-v7n.OGF` | 114,688 | `987e7ff7de81c7c89873e024699039b4a07a9598f873ed305223fc216c49b7de` | 有り（参考、b8i-v7n と同じ設定の作り直し） |
| `ogfput\netgd-ogfput-rollback-b8i-v7n.elf` | 2,459,472 | `bdc0dd42fb0935983298788129b808cc1e9f41bc7e37dbfcc1a606961368fdde` | 有り |
| `ogfput\netgd-ogfput-rollback-b8i-v6.elf` | 2,459,472 | `93d85d164089a288bb0907b13600f6acda24176723774067b9c4f377db6622c9` | 有り |
| `ogfput\netgd-ogfput-rollback-b7v14.elf` | 2,459,472 | `b85fa4acde95c8b4de836dcc5d041d071dba9bed917eed9d68a4e15915b1f8f1` | 有り |
| `ogfput\netgd-ogfput.elf`（汎用、`/pc/NETGD.OGF` を読む＝ GUI 用） | 2,459,444 | `d649f3457cb9a86b56ff87ff3e538cbe53e770acc0c4ebbc0e8144683555e3ff` | **今回作った**（`prep/hw-next` の `tools/netgd-ogfput` を `make`、OGF_PATH なし） |
| `menu\netgd-menu.elf` | 3,223,444 | `1b58ee03ada0454974c3bcdd7ec369c63a9f4d169c360a00026842bedc83aed4` | 有り（`build/netgd-b4` 8f52655b：R240 ＋ fix/menu-e008＝ b4 にセッションの終わりの失敗で E0 08 を送らない）。スクリプトはこのハッシュを期待する（`-MenuSha256`） |
| `menu\netgd-menu-r240.elf` | 3,205,720 | `1af893ea4c6de02575ac8374bd273981d05e8d275dc7f9fa7d4f6d8ede1a8aa2` | 有り（12-06 に使った R240 のビルド、比べる用） |
| `mgr-pipe\netgd-mgr.cdi` | 6,343,209 | `8bd4928024b9dc89e8aeb377fafb8d320dd3d79ca3902ecff8e625209546efd1` | 有り（カードのフォルダ 180 に入っているもの） |
| `mgr-pipe\netgd-mgr.elf` | 3,599,948 | `2247aec7552dfe601c66ff999235e9a621d9dc8ab1264cc610cdfad2237778fd` | 有り |

- 足りないもの：無し（rstgrace の 2 つも 12:49 にできた）。ただし `MANIFEST.txt` は 12-05 20:43 のままで古い（menu・v7n・h8 のハッシュが違う）。netgd-menu は 8f52655b のビルドに置き換わり、12-06 に使った R240 のビルドは `netgd-menu-r240.elf` に残した。正はこの表と P0 の記録。
- GUI は**この worktree のソースから** `py -3 -m netgd.gui` で起動する（キットの `exe\netgd\netgd-gui.exe` は 12-05 のビルドで、GDmenu # 列・VMU のアイコン・番号の整理・ファームの更新が入っていない）。PySide6 6.12.1 は入っている。

## 2. 順番と時間（合計 約 2.5〜3 時間）

| 区切り | すること | 時間 | 書き込み |
|---|---|---|---|
| P0 | 準備：キットのハッシュ、カードの一覧と GDmenu の位置、`/NGHWTEST` の中身、カードの `NETGD.OGF` のハッシュ | 5 分 | なし |
| F（a） | rstgrace を netgd-ogfput で入れる → 電源を入れ直す → netgd-mgr でカードの `NETGD.OGF` が rstgrace か確かめる | 10 分 | ファーム |
| M（b） | netgd-menu：CRAZY TAXI・cue のフォルダの起動、ゲーム中のリセット、GDmenu → ゲーム → リセット（H5） | 20〜25 分 | なし |
| G0〜G5（c） | GUI：GDmenu # 列、VMU のアイコン、番号の整理（試験用フォルダだけ）、`/NGHWTEST` の削除、ファームの更新（同じ OGF＝何も書かない） | 30〜40 分 | 試験用フォルダ・削除（了承のあと） |
| C（d） | CMD18 の A/B：inj2-old・inj2・cmd18 をそれぞれ入れ、CRAZY TAXI のタイトルまでとロード 1 回を 2 回ずつ（毎回電源を入れ直す） | 60〜75 分 | ファーム × 3 |
| Z | 最後のファームを決めて入れる（GUI の本当の書き込みの試験を兼ねられる）→ 確かめる | 10〜15 分 | ファーム |
| R（e） | 戻し（必要なときだけ） | 10 分 | ファーム |

PowerShell 5.1 を 1 つ開いて：

```powershell
cd H:\OpenGDEmu-hwprep\tools\netgd\hwtest      # （マージ後は本流の tools\netgd\hwtest）
.\hw-session-next.ps1 -List                     # 区切りの一覧
.\hw-session-next.ps1 -AllowFlash               # 全部を順に
.\hw-session-next.ps1 -From G0 -AllowFlash      # 止まったところから
.\hw-session-next.ps1 -Section R -AllowFlash    # 戻し
```

カードの番号が違うときは `-CtFolder 16 -CtPos 15 -CueFolder 179 -MgrSlot 180 -MgrMenuPos 34` で変える（既定は 12-08 の値。フォルダ 18 を足したので netgd-mgr は #33 → #34）。

## 3. 区切りごとの手順

### P0 準備（netgd-mgr、フォルダ 180）— 5 分

1. 電源を入れる。テレビ：GDmenu の一覧。
2. GDmenu で **#34（フォルダ 180、NetGD Manager）** を選んで A。テレビ：netgd-mgr の画面（IP 192.168.10.2）。数秒で出る。Enter。
3. スクリプトがキットのハッシュを出し（`MISSING` が無いこと）、info・df・カードの一覧（読むだけ）と **GDmenu の位置の表**（`hwkit_util.py positions`：ファーム・GUI・netgd-menu と同じ数え方）を出す。
4. `/NGHWTEST` の中身（PIPEBIG.BIN・PIPE2M.BIN）を表示（まだ消さない）。
5. カードの `NETGD.OGF` を PC に読み、キットのどれと同じかを出す（`RESULT: P0 card NETGD.OGF = …`）。
6. `end`（セッションを閉じる。何も書いていない）。

合格：表で CRAZY TAXI（16）が **15**、フォルダ 180 が **34**。違えば止めて番号を確かめる（スクリプトの既定を変える）。

### F（a）rstgrace を入れる — 10 分

前提：`-AllowFlash`、書き込み前レビュー済み。カードがもう rstgrace なら何もしない。

1. スクリプト：「RESET; GDmenu -> DCLOAD-IP (set 44)」。Dreamcast の **リセット**を押す → GDmenu → **DCLOAD-IP**（いつもの set 44）→ テレビ：dcload-ip の画面（192.168.10.2）。Enter。
2. スクリプトが別の窓で `dc_run.ps1 …\ogfput\netgd-ogfput-rstgrace.elf -PcRoot H:\` を走らせる。テレビ：
   - 「NetGD firmware update over the BBA」→「Drive: NetGD (…)」→「File /pc/netgd-test/hwkit/fw/NETGD-rstgrace.OGF: … version …, CRC …」
   - 「Writing NETGD.OGF on the card (header last). **Do not power off.**」（約 10 秒）
   - 「Written and verified by the drive (… sectors).」→「Hold A or START to install now」
3. **A を長押し**（約 3 秒）→ テレビ：緑で「**Installed: the drive runs the new firmware (… bytes).**」
4. スクリプトの問いに番号で答える（1 = Installed）。dc-tool-ip の窓はスクリプトが閉じる。
5. **電源を切り、5 秒待って入れる**。テレビ：GDmenu。
6. スクリプト：GDmenu → #34 で netgd-mgr を起動 → カードの `NETGD.OGF` が rstgrace のハッシュか確かめる → `end`。

合格：「Installed」、電源を入れ直したあと GDmenu が出る、カードの `NETGD.OGF` = rstgrace。
不合格：赤い字（「Nothing was written」など）→ そのまま写真を撮り、§4 の戻し（何も書かれていなければ戻す必要はない）。

### M（b）netgd-menu の起動とリセット — 20〜25 分

netgd-menu は毎回 dcload-ip から（`menu\netgd-menu.elf`、フォルダ 01 は入れ替えない）。rstgrace の猶予は**今のビルドで 8 秒**（`GD_GRACE_MS`、`52 82` のあとの最初の DC_RSTn だけ reset_goto をしない）。

| # | すること | テレビに出るはずのもの | 時間 |
|---|---|---|---|
| M1 | RESET → GDmenu → DCLOAD-IP → スクリプトが netgd-menu を送る → 約 10 秒で一覧（下に「A:Start  X:Info … START:BIOS menu」）。**X**（Info）で「Hand-off: **BIOS menu**」（既定）を確かめ、B で一覧へ。CRAZY TAXI の横の番号をスクリプトに入力。**CRAZY TAXI で A** と同時に Enter、ロゴかタイトルが出たら Enter | netgd-menu の短い表示 → 黒 → **SEGA のロゴ → Crazy Taxi のタイトル**（**GDmenu ではない**） | 5 分 |
| M2 | 同じく netgd-menu を起動し、**cue のフォルダ 179**（12-05 に送った Crazy Taxi の cue/bin。無ければ 177）で A | そのゲームのタイトル | 5 分 |
| M3 | M2 のゲームをそのまま。スクリプトが 12 秒数えて「press RESET」→ **リセット** | **GDmenu**（猶予の後なので reset_goto が働く） | 1 分 |
| M4 | （H5 の後戻りの確認）GDmenu で **CRAZY TAXI** を A（ストップウォッチ）→ タイトル → スクリプトが 12 秒数える → **リセット** | タイトル、リセットで **GDmenu** | 2 分 |
| M5（任意） | GDmenu → CRAZY TAXI を A、**3 秒後に**リセット（猶予の中）→ 12 秒後にもう一度リセット | 1 回目：**もう一度 Crazy Taxi**（猶予が働く。仕様どおりの副作用、1 回だけ）、2 回目：GDmenu | 2 分 |
| M6（任意） | netgd-menu の Info で A を押して Hand-off を「restart the console」にし、CRAZY TAXI | Crazy Taxi のタイトル | 5 分 |
| M7（任意） | netgd-menu で START →「Go back to the BIOS menu?」で A（`52 82` なし） | **GDmenu**（R242 はこの道を変えていない。今までどおり） | 3 分 |

合格：M1・M2 がゲーム、M3・M4 が GDmenu（`RESULT: M summary: rstgrace pass=True`）。
不合格のとき：M1 か M2 で GDmenu が出た → 猶予が効いていない（52 82 の後に DC_RSTn まで 8 秒より長い、または `t_gd` が立たない）。M3・M4 でゲームのまま → 猶予が長すぎる・消えない（**H5 の後戻り、重い**）。どちらも次の G は続けてよい。最後のファーム（Z）を cmd18 か b8i-v7n にする。

### G0〜G5（c）GUI を実機で（netgd-mgr のフォルダ 180）— 30〜40 分

GUI はスクリプトが `py -3 -m netgd.gui`（この worktree のソース）で起動する。GUI で「接続」（ホスト 192.168.10.2）。

- **G0 試験用フォルダを作る**：RESET → GDmenu → #34 → netgd-mgr。スクリプトが `/900` と `/905` を作り、それぞれに `NGRNTEST.TXT`（印 A と B）を置く（Dreamcast が A を求めたら A）。位置の表で 900・905 は「skip」（イメージなし）、ほかの位置は P0 と同じ。
- **G1 GDmenu # 列**：スクリプトが期待の表を出す。GUI の SD の木の「GDmenu #」列が同じか（CRAZY TAXI 15、フォルダ 180 は 34、900・905 は「スキップ」）、M で netgd-menu に出た番号とも同じか、テレビの GDmenu でフォルダ 180 が 33 番目か、を y/n で。
- **G2 VMU のアイコン（読むだけ）**：A1 に VMU（どれでもよい、書かない）。スクリプトが `vmu ls a1` を出す。GUI の VMU の欄で A1 を選ぶ → 各セーブにアイコン（複数枚なら選んでいる間アニメーション）・名前・ブロック数・説明。「?」のアイコン（VMS ヘッダなし）があれば名前をメモ。**復元・追加・削除は押さない**。
- **G3 番号の整理（試験用フォルダだけ）**：
  - 決めたこと（安全のため）：本物のゲームのフォルダは**一切動かさない**。整理の対象は 900 以上の試験用フォルダだけ（P0 で 900 以上の番号フォルダが無いことを確かめ済み、試験用フォルダはイメージなしなので GDmenu の位置も変わらない）。「詰める」は本物のフォルダを動かす計画になるので、**プレビューを見るだけで実行しない**。
  - 手順：
    1. SD の上の「番号の整理...」→「詰める」→ 表（現在 → 変更後、GDmenu # 前 → 後）を見る → **実行しない**で「やり直す」。
    2. `905` を選ぶ →「番号を指定...」→ `903` → 表で変わる行（黄色の太字）が **905 → 903 の 1 行だけ**か見る →「実行...」→ 確認の一覧が **`905 → 903` だけ**なら「はい」。ほかの名前が 1 つでもあれば「いいえ」。
    3. もう一度「番号の整理...」→ `900` を選ぶ →「下へ」→ 表が **900 ⇔ 903 の入れ替えだけ** →「実行...」→ 確認の一覧が `900 → 903` と `903 → 900` だけなら「はい」。
  - スクリプトが前後のカードの一覧を比べ（`hwkit_util.py diffsnap`）、**試験用フォルダの外が 1 つでも変わっていれば止まる**（そのときはセッションを閉じず、GUI の「中断した整理 → 元に戻す」で戻す、§4）。印の位置（`/900` = B、`/903` = A、`/905` は無い）も確かめる。
- **G4 削除（その場の了承が要る）**：
  1. スクリプトが `/NGHWTEST` の中身を出し、**`DELETE` と打ったときだけ**先へ。GUI で `NGHWTEST` を右クリック →「削除」→ 確認の一覧が `/NGHWTEST/…` の 2 ファイルだけなら「はい」。残っていれば、スクリプトがコマンドで消すか聞く。
  2. 試験用フォルダ（`/900`・`/903`）も同じく `DELETE` のあと GUI で消す（残りはスクリプトが消す。スクリプトが作ったフォルダの番号だけ）。
  3. 最後のカードの一覧を P0 と比べる（NGHWTEST と試験用フォルダのほかは同じはず）。
- **G5 GUI のファームの更新（同じ rstgrace ＝「すでに動いている」の道）**：
  1. GUI：「ファイル → ファームウェア更新...」。.ogf = `H:\netgd-test\hwkit\fw\NETGD-rstgrace.OGF`、netgd-ogfput.elf = `H:\netgd-test\hwkit\ogfput\netgd-ogfput.elf`（汎用）。窓にバージョン・CRC・大きさ（緑）。
  2. 「開始」→ GUI がセッションを終え、「リセットして DCLOAD-IP」と出る → Dreamcast：**リセット → GDmenu → DCLOAD-IP**。
  3. テレビと GUI：「**The drive already runs this firmware. Nothing to do.**」（＝何も書かない）→ Dreamcast で START でプログラムが終わる。
  4. もし「Hold A or START to install」が出たら（今のファームが rstgrace でない）、**B（今は入れない）**を押して答えは 2。
  - rollback の OGF で本当の書き込みを試すのはここではしない（書き込みが 2 回増える）。本当の書き込みは Z で最後のファームを GUI で入れて試せる。

### C（d）R239 CMD18 の A/B — 60〜75 分

**途中で止めたとき**：ドライブには注入ビルド（SDW なし＝ netgd-mgr でカードを読み書きできない）が残る。`-From C` で続けるか、`-Section Z`（最後のファーム）か `-Section R`（戻し）で入れ替える（どれも `-AllowFlash`）。スクリプトも止まったときにそう表示する。

注入ビルドでは、窓の読みの 50 回目と 100 回目に SD の誤りが入る（GDmenu の一覧か起動の早いうち）。ファームは DC のリセットでは初期化されないので、**毎回電源を入れ直してから**測る（注入の数え直し）。

ビルドごとに（inj2-old → inj2 → cmd18 の順）：

1. **書く**：RESET → GDmenu → DCLOAD-IP → スクリプトが `netgd-ogfput-cmd18-….elf` を送る → 「Writing …」→「Written and verified」→ **A 長押し** →「Installed」→ **電源を切って入れ直す**（5 分）。
2. **1 回目**：GDmenu で **CRAZY TAXI（16）** を A と同時に Enter → **Crazy Taxi のタイトル（ロゴと音楽）**で Enter。続けて、タイトルで START → ARCADE（設定は普通）→ **AXEL** を選び、**運転手を決める A** と同時に Enter → **レースが始まった瞬間**（車が道にいてタイマーが動く）に Enter。止まり・引っかかりがあればメモ。（スマホのストップウォッチを使うなら、2 回目の Enter のかわりに秒を入力する。）
3. **電源を切って入れ直す** → 2 回目を同じように。
4. もう一度電源を入れ直してから次のビルドへ。

期待：**B（inj2）≒ C（cmd18）**、**A（inj2-old）は目に見えて遅い**（2 回の注入のあと電源を切るまで CMD17）。B で 2 回目の注入は再初期化（約 120 ms）を通るが止まらない。スクリプトが最後に平均を出す（`RESULT: C mean …`）。

### Z 最後のファーム — 10〜15 分

| M の結果 | C の結果 | 入れるもの |
|---|---|---|
| 合格 | B ≒ C（または差が小さい） | **rstgrace**（R239 の戻しも入っている：R242 は R239 を含む `build/netgd-b4` の上） |
| 不合格 | B ≒ C | **cmd18**（netgd-menu から起動すると GDmenu に戻る問題は残る） |
| どちらも問題 | — | **b8i-v7n**（R226 の製品、H1〜H5 合格） |

入れ方は 2 つから選ぶ：netgd-ogfput の ELF（C と同じ）か **GUI のファームウェア更新**（本当の書き込みの道の試験を兼ねる。手順は G5 と同じで、テレビで「Hold A or START to install」が出たら **A 長押し** →「Installed」）。そのあと電源を入れ直し、netgd-mgr でカードの `NETGD.OGF` が選んだものか確かめ、最後に GDmenu → CRAZY TAXI → タイトル → リセットで GDmenu に戻るかを見る。

## 4. 戻し方（e）

1. **BBA（いつもの道）**：`.\hw-session-next.ps1 -Section R -AllowFlash` → 番号（1 = b8i-v7n、2 = b8i-v6、3 = b7v14、4 = cmd18、5 = rstgrace）→ RESET → DCLOAD-IP → A 長押し → 電源を入れ直す。手で：`dc_run.ps1 H:\netgd-test\hwkit\ogfput\netgd-ogfput-rollback-b8i-v7n.elf -PcRoot H:\`。
2. **SD（BBA が使えないとき、注入ビルドで netgd-mgr が書けないときも）**：SD を PC に挿し、`H:\netgd-test\hwkit\fw\rollback-b8i-v7n.OGF`（など）を**ルートの `NETGD.OGF` に上書き**して戻し、電源を入れる（常駐部が数秒で書く）。
3. **本体が起動しない**：2 と同じく正しい `NETGD.OGF` を置いて電源を入れる。ボタンを押したまま電源を入れても常駐部が書き直す（README §6）。
4. **番号の整理が途中で止まった・試験用フォルダの外が変わった**：セッションを閉じず、GUI の「番号の整理...」→「元に戻す」（ジャーナル `%APPDATA%\netgd\renumber-*.json`）。カードの一覧は `H:\netgd-test\hwkit\session-next\<P0 の日時>\g3-before.json` に残っている。
5. **netgd-mgr（180）に問題**：176（旧版）・178（R231 版）がカードに残っている。

## 5. 報告してほしいこと

- `H:\netgd-test\hwkit\session-next\<P0 の日時>\results.txt` と `cmd18.csv`（止まったときはログのファイルも）。
- M1・M2 でテレビに出たもの（ゲームか GDmenu か）と秒、M3・M4 のリセットの結果。
- G1〜G5 の様子（ずれた番号、「?」のアイコン、GUI のエラーの文）。
- 不合格の項目では、テレビの写真とそのときしたこと。

## 6. 開いている問い

1. rstgrace は LOG R242 のビルド（`553a6017…`）。作り直したら、レビューのあとで `-RstgraceSha256` を新しい値にする（違うままでは書かない）。猶予は 8 秒（`GD_GRACE_MS`）。変われば M3・M4 の 12 秒を `-ResetAfterS` で直す。
2. cue のフォルダは 179 でよいか（無ければ `-CueFolder 177`）。
3. CRAZY TAXI の「ロード 1 回」の決め方（今は「運転手を決めてからレースが始まるまで」）。別の場面がよければ変える。
4. 最後のファームを GUI で入れて、本当の書き込みの道を試すか（Z で選ぶ）。
5. 試験のあとフォルダ 176・178 の古い netgd-mgr を残すか。
