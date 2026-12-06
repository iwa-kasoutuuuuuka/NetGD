# NetGD マネージャー（GUI）

`tools/netgd` の PC 側 API（`docs/design/netgd-manager.md` §14）を使う Windows 向けのデスクトップアプリ。
SD カードのゲームフォルダと VMU のセーブを、BBA で直結した Dreamcast（`netgd-mgr`）に対して操作する。
画面は日本語が既定（メニューの「言語」で English に切り替え。再起動なしですぐ切り替わる）。
配色はライト / ダーク / システムに合わせる（既定）から選べる（メニュー「表示」）。

> 状態（2026-12-04）：GUI のロジックは疑似 Dreamcast（メモリ内）で単体テスト済み。**Qt の画面は PySide6 未導入のため
> まだ一度も表示していない。実機では何も確かめていない。**

![メイン画面（スクリーンショット予定）](docs/img/gui-main.png)

## 必要なもの

```
py -3 -m pip install PySide6              # 画面を出すのに必要
py -3 -m pip install pyinstaller          # exe を作るときだけ
```

Python 3.10 以上。PySide6 が無いと `python -m netgd.gui` は導入コマンドを表示して終了する（終了コード 2）。

## 起動

```
cd tools\netgd
py -3 -m netgd.gui                 # 実機（Dreamcast 192.168.10.2）
py -3 -m netgd.gui --demo          # 疑似 Dreamcast（ネットワーク不要。画面の確認用）
py -3 -m netgd.gui --lang en --host 192.168.10.2
py -3 -m netgd.gui --theme dark    # この起動だけの配色（system / light / dark）
```

設定は `%APPDATA%\netgd\gui.json`（IP、言語、テーマ、dc-tool-ip のパス、VMU バックアップの保存先、ダウンロード先、
VMU Workbench のフォルダと URL）。メニュー「ファイル → 設定...」で変更できる。
`--lang` / `--theme`（環境変数 `NETGD_LANG` / `NETGD_THEME` も同じ）はその起動だけで、gui.json は書き換えない。

### 言語とテーマ

- **言語**（メニュー「言語」、または設定）：日本語 / English。選んだ瞬間にメニュー・ボタン・見出し・列名・
  状態表示・ツールチップ・ドロップの案内が切り替わり、gui.json に保存される。SD の一覧や VMU の内容は読み直さない
  （開いたフォルダや選択もそのまま）。転送中に切り替えても転送は続き、次の進捗表示から新しい言語になる。
  開いている確認ダイアログの本文と、下のステータスバーに出ている実行中の操作名は、出たときの言語のまま。
- **テーマ**（メニュー「表示」、または設定）：
  - **システムに合わせる**（既定）：Windows の「アプリ モード」（ライト / ダーク）に従う。Qt 6.5 以上は
    `QStyleHints.colorScheme()` で判定し、Windows 側の切り替えにもその場で追従する。判定できないときはレジストリ
    `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` の `AppsUseLightTheme` を読む
    （このときは自動追従せず、テーマを選び直したときに読み直す）。
  - **ダーク**：Fusion スタイルと暗いパレット（交互行、無効な文字、リンク、ツールチップも暗色向け）。
  - **ライト**：Windows がライトなら Qt 標準のスタイル（windows11）のまま。Windows がダークのときは Fusion と明るいパレット。
  - 状態表示の色（赤＝リセットしてください、黄＝案内・ARM 不可、緑＝ARM 書き込み可、灰＝保護された項目と
    ドロップの案内）はテーマごとに読みやすい色に変わる。切り替えはすぐ反映され、gui.json の `"theme"` に保存される
    （古い gui.json に `"theme"` が無ければ `system`）。

## 画面

### 接続バー（上）

| 部品 | 内容 |
|------|------|
| Dreamcast の IP | 既定 `192.168.10.2`。最後につながったアドレスを覚え、起動時にそのアドレスへ裏で 1 回だけ短く問い合わせ（約 2.5 秒、再送なし）、答えがあれば接続する（無ければ「未接続」と「起動」の案内。その間も「接続」「起動」は押せる） |
| 接続 | `netgd-mgr` が既に動いているとき（GDmenu から CDI で起動した場合など） |
| 起動 (dc-tool-ip) | `netgd.launch` で dc-tool-ip を起動し、`netgd-mgr.elf` を dcload-ip に送って立ち上げる |
| 状態 / ARM | 接続先（アプリ・版・モード・ファーム）と SD 書き込みセッションの状態 |
| セッション終了 / リセット | DISARM してセッションを閉じる。終わると「Dreamcast をリセットしてください」のダイアログが出るので、**Dreamcast のリセットボタン**を押す（b4 のファームはリセット後にカードを読み直す）。dc-tool-ip は強制終了しない |

### SD カード（左）

![SD カードのツリー（スクリーンショット予定）](docs/img/gui-sd.png)

- 番号フォルダ（`01`〜`9999`）を数字の順に表示。ゲーム名はまずフォルダの `name.txt`、一覧のあとで裏で 1 フォルダずつ `GET /api/sd/title`（IP.BIN の題名、無ければ name.txt）を聞いて差し替える（処理中は止め、中身が変わっていないフォルダは聞き直さない）、サイズ、空き容量。
- 保護されている項目（`01` メニュー、`NETGD.BIT`/`NETGD.OGF`、マウント中のフォルダ、`GDEMU.ini` など）は**灰色＋錠前のアイコン**。
  名前の変更・削除はメニューで選べない。DC 側のガードが拒否したときも「保護されています」と表示する。
- 右クリック：名前の変更／削除／新しいフォルダ／PC にダウンロード／検証（CRC）。
  削除は消すパスとサイズの一覧、保護されていて消さない項目を表示して確認する。
- **ドラッグ＆ドロップ**：エクスプローラーから GDI / CDI をツリーに落とすと送信。フォルダの上に落とせばそのフォルダ、
  空いている所なら次の空き番号のフォルダ。GDI はトラックファイルも一緒に送る。ファイル（イメージ以外）はそのフォルダにコピー。
  送る前に大きさと予想時間（`netgd_send.estimate`）を確認する。

### 転送バー（下）

進捗バー、速度、残り時間。**キャンセル**で止め、**再開**で続きから送る（イメージは `NETGD.CKP` から。
通信が切れた・ARM が切れたときも再開できる）。

### VMU（右）

![VMU（スクリーンショット予定）](docs/img/gui-vmu.png)

- スロット A1〜D2 と、選んだ VMU のファイル（**アイコン**、名前、ブロック数、コピー禁止、説明）。
- **アイコンと説明**：各セーブの VMS ヘッダ（データファイルは先頭、ゲームファイルは 2 ブロック目 = 0x200）から
  アイコンの 1 枚目（32×32、16 色 ARGB4444）を一覧に、選んだファイルは下の欄に 3 倍の大きさで表示する。
  アイコンが 2 枚以上あれば、選んでいる間だけアニメーションする（速度はヘッダの値、1/30 秒単位）。
  下の欄には VMS の説明（16 バイト）・DC の説明（32 バイト、Shift-JIS）・作成したソフト・アイコン枚数・CRC の状態も出る。
  netgd-mgr にはファイルの一部だけ読む API が無いので、一覧の後に裏で VMU 1 台につき 1 回だけ 128 KiB のイメージを読み、
  一覧の ETag ごとに覚えておく（変わっていない VMU は読み直さない。フォルダのゲーム名の取得の後、操作中は読まない）。
  ヘッダが無い・壊れているファイルは「?」の代わりのアイコンと「VMS ヘッダがありません」（落ちない）。
- **PC にバックアップ**：128 KiB のイメージを `VMU バックアップの保存先\<スロット>\YYYYMMDD-HHMMSS.vmu` に保存（履歴）。
- **バックアップから復元 / セーブを追加 / ファイルを削除**：確認のあと、Dreamcast の画面に許可が出る。
  「**Dreamcast で A を押してください**」の表示中に A で実行、B で取り消し、60 秒で時間切れ（どちらも何も変わらない）。
  書き込みの前に、その VMU の今のイメージを必ず履歴に保存する（設計 D10）。コピー禁止のセーブは削除できない。
- **VMU Workbench で開く**：`http://localhost:8765/` が開いていればそれを、無ければ設定のフォルダ
  （既定 `H:\DC\tools\vmu-workbench`）で `node serve.js` を起動してブラウザで開く。

### ファームウェア更新（ファイル → ファームウェア更新...）

GDEMU 6.0 の NetGD（b4、BBA 更新つき）のファームウェアを、BBA 経由で `tools/netgd-ogfput`（`netgd-ogfput.elf`）を使って入れ替える。
今まで手で `dc-tool-ip -x netgd-ogfput.elf` していた作業を、ファイルの検査から結果の表示まで 1 つの窓で行う。

![ファームウェア更新（スクリーンショット予定）](docs/img/gui-fw.png)

1. **更新ファイル（.ogf）を選ぶ**：PC 側で netgd-ogfput と同じ検査をする（`netgd/ogf.py`、`ogfput.c` `ogp_check_image` の移植：
   形式 3・16 KB 配置・SAM3U2E のアプリ 1 個・長さが上限 0x1BE00 以下・ヘッダ / データ / 記述子 NGAP / 末尾の CRC・
   イメージがファイルいっぱい）。通ればバージョン・CRC・大きさを表示、だめなら理由を赤字で表示して「開始」できない。
   SD の一覧に `NETGD.OGF` が出ていれば、その大きさとも比べる（違えば注意を出すが止めない。一覧が古いこともあり、
   Dreamcast 側の netgd-ogfput が書き込む前にドライブの INFO ともう一度比べて、違えば何も書かずに断る）。
2. **netgd-ogfput.elf**：設定に覚える。既定は環境変数 `NETGD_OGFPUT_ELF`、exe の隣、`tools/netgd-ogfput/netgd-ogfput.elf` の順。
   dc-tool-ip は「起動」と同じ探し方（設定 → `DC_TOOL_IP` → exe の隣 → DreamSDK → `PATH`）。
3. netgd-mgr とつながっているときは、先に確認してセッションを終了し、netgd-mgr を dcload-ip に戻す（同時には動かせない）。
   SD に書き込みがあったセッションなら、Dreamcast をリセットして GDmenu から DCLOAD-IP を起動するよう表示する。
4. **開始**：まず dc-tool-ip・ELF・IP アドレスを確かめ（だめならここで止まり、何も止めない）、確認のあと、
   動いている dc-tool-ip があれば（PID を表示して）止めてよいか聞く。一時フォルダへのコピーはもう一度検査し、
   確認したときとバージョン・CRC が違えば（途中でファイルが置き換わった）起動しない。
   選んだファイルを一時フォルダに `NETGD.OGF` としてコピーし、そのフォルダに `subst` で空いているドライブ文字（Z: から下）を付けて、
   そこで `dc-tool-ip -t <IP> -x netgd-ogfput.elf` を起動する。dc-tool-ip は Windows では `/pc/…` を「今のドライブのルート」として
   出すため（`-c` は無い。dc-bba-tools の `dc_run.ps1` も起動フォルダのドライブが `/pc/`）。終わればドライブ文字と一時フォルダは消す。
   実際のドライブのルートには何も書かない。
5. dc-tool-ip の出力（`[netgd-ogfput] …`）をそのまま下の欄に流し、手順と案内を切り替える：
   「GDmenu で DCLOAD-IP を起動」→ 転送・確認 → 書き込み（進捗。**電源を切らない**）→「**Dreamcast で A を長押し**」→ 完了。
   結果は行から判断：`Installed:`＝完了、`Nothing was written`＝何も書いていない（直前の行が理由）、
   `already runs this firmware`＝既に同じ、`not applied`＝B で今は入れない（次の電源投入で入る）、
   `The running firmware is unchanged`＝書き込み失敗（もう一度）、`did not answer in time`＝確認できず（電源を入れ直して確認）。
   最後に Dreamcast で START を押すとプログラムが終わり、dc-tool-ip も終わる。
6. 書き込み中・インストール中は窓を閉じられない（dc-tool-ip を止めると Dreamcast 側のコンソール出力が止まるため）。
   閉じる前に届いている行を必ず読んでから判断する。A 待ちのときは、SD のファイルは書き込み・検査済みなので、
   警告（閉じると A を押してもインストールが進まない・確かめられないことがある。先に B が安全。次の電源投入で入る）を
   確認すれば閉じられる。

ERASE や常駐部（ブートローダー）の書き込みはこの窓からはできない（netgd-ogfput が書くのは SD の `NETGD.OGF` の中身だけ。
最初の 1 回は詰めた `NETGD.OGF` を PC で SD のルートにコピーしておく：`tools/netgd-ogfput/README_ja.md`）。
dc-tool-ip の出力は `%LOCALAPPDATA%\netgd\logs\ogfput_<日時>.log` にも残る。`--demo` では台本どおりに動く疑似の dc-tool-ip で試せる。
**実機ではまだ試していない**（netgd-ogfput 自体も実機未確認）。

## エラーの表示

| 状況 | 表示 |
|------|------|
| 通信できない | LAN ケーブル・IP・dc-tool-ip を確認するよう案内。転送は「再開」で続きから |
| タイムアウト | もう一度。続くならセッション終了 → Dreamcast をリセット |
| 保護されたファイル | 「〜は保護されています。変更・削除はできません」 |
| ARM が切れた（`rearm_needed`） | 再 ARM するか確認 → 再 ARM 後にもう一度実行 |
| Dreamcast で B ／ 時間切れ | 「取り消されました」／「時間内にありませんでした」。何も変更していない |
| 空き不足・既にある | それぞれの理由を表示 |

## 構成（開発者向け）

```
netgd/gui/
  app.py           入口（python -m netgd.gui）。PySide6 が無ければ導入方法を表示
  backend.py       GUI が使う操作のインターフェースと例外（Qt なし）
  adapter.py       backend を netgd.client / ops / vmu / launch で実装（例外の対応づけ、VMU 書き込み前の退避）
  fake_backend.py  メモリ内の疑似 Dreamcast（テストと --demo）
  models.py        表示用のモデル（ツリー、削除の確認、ドロップの計画、ETA、VMU、設定、エラー文）
  controller.py    画面の操作 → 作業スレッドで backend → 結果を画面へ（Qt なし、テスト対象）
  fwmodel.py       ファームウェア更新の案内（netgd-ogfput の行 → 手順・文言、Qt なし）
  fw_dialog.py     ファームウェア更新の窓（Qt）
  vmu_icons_qt.py  VMU アイコンの QPixmap 化と代わりのアイコン（Qt）
  workers.py       Qt の作業スレッド（QThreadPool、結果は UI スレッドへシグナルで）
  window.py        Qt の画面（受け身の View）
  i18n.py          日本語 / 英語の文字列（実行中に切り替え可。キーは両方の表に必ずある：テストで確認）
  theme.py         ライト / ダーク / システム（判定ロジックは Qt なしでテスト済み）
netgd/ogf.py       NETGD.OGF の検査（netgd-ogfput の ogp_check_image の移植、Qt なし）
netgd/vmsicon.py   VMS ヘッダ（説明・パレット・アイコン）の読み取り、VMU イメージ全体からの一括取得（Qt なし、壊れた入力に強い）
netgd/ogfrun.py    netgd-ogfput の起動（一時フォルダ + subst で /pc/、dc-tool-ip の出力を 1 行ずつ、行の分類）
packaging/
  netgd.spec       PyInstaller（1 フォルダ、netgd-gui.exe と netgd.exe）
  build_exe.ps1    ビルドと起動の確認
  netgd_gui_entry.py / netgd_cli_entry.py   exe の入口
```

テスト（PySide6 不要。Qt の画面のテストだけ PySide6 があるときに動く）：

```
cd tools\netgd
py -3 -m unittest discover -s tests -p "test_gui*.py"
```

## exe を作る

```
powershell -ExecutionPolicy Bypass -File tools\netgd\packaging\build_exe.ps1
tools\netgd\dist\netgd\netgd-gui.exe --demo
```

`dist\netgd\` フォルダごと配る（1 フォルダ形式、約 61 MB。GUI の `netgd-gui.exe` とコマンドの `netgd.exe` が入る）。
詳しくは `README_ja.md` の「exe にする」。
「起動 (dc-tool-ip)」を使うなら、`netgd-mgr.elf`（と必要なら `dc-tool-ip.exe`）を `netgd-gui.exe` と同じフォルダに置く（または環境変数 `NETGD_MGR_ELF`・`DC_TOOL_IP`）。
`--demo` の保存先と設定は `%TEMP%\netgd-demo`（本物のバックアップ履歴や設定には書かない）。
