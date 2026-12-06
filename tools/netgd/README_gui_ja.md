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

#### GDmenu # 列（起動される位置）

NetGD b4 の `52 82 n`（GDmenu からの起動）は**フォルダ番号ではなく位置**で選ぶ：n ＝ 番号の小さい順に数えて
n 番目の「イメージのある」番号フォルダ。イメージ（GDI / CDI / CUE。ISO は数えない）の無いフォルダは数えず、
番号が飛んでいても詰めて数える。`01`（GDmenu 本体）がイメージを持っていれば 1 番目。

| 表示 | 意味 |
|------|------|
| `3` | GDmenu の 3 番目（番号どおり） |
| `4  (≠06)`（黄・太字） | フォルダ 06 だが 4 番目に起動される（前にイメージの無いフォルダがあるか、番号が飛んでいる） |
| `スキップ`（灰） | イメージが無いので数えられない。後ろのフォルダが 1 つずつ前にずれる |
| `重複`（赤・太字） | `08` と `008` のように同じ番号が 2 つあり、ディレクトリ順で先の方だけが起動される |

規則はファーム（`mcu/netgd/src/b4_card.rs`、`common/discimg/src/slot.rs`）と netgd-menu の
`tools/netgd-menu/src/nm_fwpos.c` と同じ（2〜4 桁の数字の名前、値 1〜9999、`0151` は 151、拡張子は 8.3 名の 3 文字）。
計算は `netgd/gdpos.py`（Qt なし、`tests/test_gdpos.py`）。送信・削除・名前の変更のあと一覧を読み直すたびに更新される。
PC からは FatFs の長い名前しか見えないので、生の 8.3 名に空白がある・属性ビットが特殊・先頭クラスタ 0 といった
ファームだけが別扱いする壊れたエントリは見分けられない（PC のツールでは作られない。疑わしいときは Dreamcast の
netgd-menu の表示が正）。

### 転送バー（下）

進捗バー、速度、残り時間。**キャンセル**で止め、**再開**で続きから送る（イメージは `NETGD.CKP` から。
通信が切れた・ARM が切れたときも再開できる）。

- 表示は `05  42%  1.1 GiB / 2.6 GiB  3.2 MiB/s  残り 約 7 分 40 秒`（イメージ送信・ファイル送信・ダウンロード・
  netgd-mgr のインストール）。速度は直近 8 秒の移動平均（`netgd/xferrate.py`、Qt なし、`tests/test_xferrate.py`）。
  最初の 1 秒は「速度を計測中」、2 秒までは残り時間を予想モデル（`netgd_send.estimate`）から出す。
  再開した送信は再開後に動いた分だけで測る。DC の A ボタン待ちなどで止まると速度は下がり、8 秒たつと忘れる。
  書き込み後の検証（100% のまま DC が CRC を読む間）は残り時間を出さない。
- 終わると最後の行に大きさ・かかった時間・平均速度を足す（例：`完了: 05  （2.6 GiB、13 分 02 秒、平均 3.4 MiB/s）`）。
- **終了の通知**：転送が終わった（成功・失敗）ときに NetGD マネージャーのウィンドウが前面にない（別のアプリを
  使っている・最小化している）と、Windows の通知（タスクトレイのアイコンから）を出す。アイコンは通知の間だけ出て、
  クリックするかウィンドウに戻ると消える（30 秒で自動的に消える）。自分でキャンセルしたときは出さない。
  「設定」の「転送が終わったら Windows の通知で知らせる」で切れる（gui.json の `"notify": "0"`）。

### VMU（右）

![VMU（スクリーンショット予定）](docs/img/gui-vmu.png)

- スロット A1〜D2 と、選んだ VMU のファイル（名前、ブロック数、コピー禁止）。
- **PC にバックアップ**：128 KiB のイメージを `VMU バックアップの保存先\<スロット>\YYYYMMDD-HHMMSS.vmu` に保存（履歴）。
- **バックアップから復元 / セーブを追加 / ファイルを削除**：確認のあと、Dreamcast の画面に許可が出る。
  「**Dreamcast で A を押してください**」の表示中に A で実行、B で取り消し、60 秒で時間切れ（どちらも何も変わらない）。
  書き込みの前に、その VMU の今のイメージを必ず履歴に保存する（設計 D10）。コピー禁止のセーブは削除できない。
- **VMU Workbench で開く**：`http://localhost:8765/` が開いていればそれを、無ければ設定のフォルダ
  （既定 `H:\DC\tools\vmu-workbench`）で `node serve.js` を起動してブラウザで開く。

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
  workers.py       Qt の作業スレッド（QThreadPool、結果は UI スレッドへシグナルで）
  window.py        Qt の画面（受け身の View）
  i18n.py          日本語 / 英語の文字列（実行中に切り替え可。キーは両方の表に必ずある：テストで確認）
  theme.py         ライト / ダーク / システム（判定ロジックは Qt なしでテスト済み）
netgd/gdpos.py     GDmenu の位置（b4 の 52 82 n の数え方、Qt なし）
netgd/xferrate.py  転送速度（移動平均）と残り時間（Qt なし）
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
