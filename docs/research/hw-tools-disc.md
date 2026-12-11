# DC TOOLBOX ディスク（フェーズ 1）の実機試験の手順

対象：`tools/netgd-menu` の Tools メニュー（X）と、そこから起動する dcload-ip・netgd-mgr（KOS の `arch_exec`）。ブランチ `feat/menu-tools`（2026-12-10）。仕組みと制限は `tools/netgd-menu/README_ja.md` の「Tools メニューと DC TOOLBOX ディスク」。
**ここに書いたことはどれも実機ではまだ確かめていない。** 結果は LOG に新しい項目として書く。

## 用意

- ファーム：今のカードのもの（b4 rstgrace、R245）のまま。ファームは変えない。
- PC：直結ケーブル、PC 側 192.168.10.1/24（いつもの設定）。Dreamcast 側は 192.168.10.2。
- カード：`H:\OpenGDEmu-wt-tools\tools\netgd-menu\build\sd\dc-toolbox\` を**フォルダごと**空いている番号のフォルダ（下では例として `/07`。実際の番号に読み替える）に入れる。中身は `DC-Toolbox.cdi`（4,131,017 B、sha256 `42c39eff…`）・`name.txt`（`DC TOOLBOX`）・`NETGD-MGR.TAG`。
  - カードリーダーで入れるか、BBA なら今の netgd-mgr（GDmenu の NETGD MANAGER、または `netgd start`）で
    `cd H:\OpenGDEmu-wt-tools\tools\netgd; py -3 -m netgd install-mgr H:\OpenGDEmu-wt-tools\tools\netgd-menu\DC-Toolbox.cdi --slot 7`
    → Dreamcast に `Protect /07 as netgd-mgr's own folder (NETGD-MGR.TAG)?` → **A**。
    注意：今カードにある netgd-mgr は `DC TOOLBOX` の題名を知らない古い版なので、**目印を付けるところで断られる**（`not_mgr`、`title`）。そのときは CDI は入っているので、`NETGD-MGR.TAG` はカードリーダーで入れるか、新しい netgd-mgr（`H:\OpenGDEmu-wt-tools\tools\netgd-mgr\netgd-mgr.elf` を `py -3 -m netgd start --elf <それ>` で dcload から起動）で `install-mgr` をやり直す。
  - 今の dcload-ip（`02`）と netgd-mgr（`03`）のフォルダは**消さない**。
- 記録：各手順で TV に出た文字（写真があればよい）、かかった時間、PC のコマンドの出力。

## T1 起動（GDmenu → DC TOOLBOX）

1. 電源 → GDmenu → **DC TOOLBOX** を選んで起動。
2. 見ること：
   - 1 行目 `DC TOOLBOX 0.1.0` と右端の `fw 5.20.0`（ファームの版）。
   - 一覧：ゲームのフォルダと、`DC TOOLBOX`（自分のフォルダ）が出る。`NETGD` という行は出ない。
   - 下の行 `A:Start  X:Tools  Y:Network  START:BIOS menu`。
   - 一覧が出るまでの時間。
3. 黒い画面のままなら、何秒待ったか、コントローラーのリセット（A+B+X+Y+START）で GDmenu に戻るかを記録。

## T2 Tools メニュー

1. 一覧で **X**。見ること：
   - `Tools` の見出し、4 行：`> Information      firmware, card, hand-off`、`  SD / VMU Manager built-in  524788 bytes`、`  dcload-ip        built-in  23904 bytes`、`  Back             to the list`。
   - 下の 2 行 `A:Choose  B:Back`／`Up/Down:Select`。
2. 下を押して SD / VMU Manager・dcload-ip の行へ。下に `SD card   /NETGD/TOOLS/NGMGR.BIN`、`          none`、`Built-in  524788 bytes`、`A starts the built-in copy.` が出る。
3. 上に戻って Information で **A** → 今までの情報画面（Firmware・Protocol・Reset・GDEMU.INI…）。**B** → Tools メニュー（カーソルは Information のまま）。もう一度 **B** → 一覧。
4. X → 下 3 回（Back）→ A → 一覧。

## T3 dcload-ip（Tools → dcload-ip）

1. 一覧で X → 下 2 回（dcload-ip）→ **A**。
2. 見ること：`Starting dcload-ip ...`、`the copy built into this menu`、`23904 bytes  CRC-32 xxxxxxxx`（この 8 桁を記録）、`SD session ended, network stopped.` が約 0.7 秒 → dcload-ip の画面に変わるか。
   - dcload-ip の画面：**フォルダ `02` の dcload-ip と同じ画面になるはず**（組み込み版は `02` の CDI の中身とバイト単位で同じ dcload-ip 2.0.3、IP 192.168.10.2 固定）。版 `2.0.3`、MAC、IP `192.168.10.2`、状態 `idle...`。違いは起動のしかた（BIOS ではなくメニューの arch_exec）だけなので、`02` と違う表示・動きがあればそれを記録。
3. PC（PowerShell）：
   - `ping 192.168.10.2` → 答えがあるか。
   - `& C:\DreamSDK\opt\toolchains\dc\bin\dc-tool-ip.exe -t 192.168.10.2 -x H:\OpenGDEmu-wt-tools\tools\netgd-menu\netgd-menu.elf`
     → 送信が終わり、TV に netgd-menu の一覧が出るか（dcload の下で動く。PC のコンソールに KOS の出力）。PC の dc-tool-ip も dcload も 2.0.3 で、いつもの組み合わせ。失敗したらエラーの文をそのまま記録。
   - 終わったら PC の dc-tool-ip を Ctrl+C、Dreamcast をリセット → GDmenu。
4. 比べるなら、別の機会に GDmenu から `02` の dcload-ip を起動したときの画面・送信の速さと並べる。
5. 失敗したとき：`Starting dcload-ip ...` のまま止まる／黒い画面／dcload の画面は出るが ping に答えない、のどれかを記録。

## T4 SD / VMU Manager（Tools → SD / VMU Manager）

1. GDmenu → DC TOOLBOX → X → 下 1 回（SD / VMU Manager）→ **A**。
2. 見ること：`Starting SD / VMU Manager ...`、`the copy built into this menu`、`524788 bytes  CRC-32 xxxxxxxx` → netgd-mgr の画面：
   - 1 行目 `netgd-mgr 0.1.0  (standalone)`（**`(dcload)` でないこと**。T3 の後に電源を切らずにリセットしただけなら、dcload の跡がメモリに残っていないかもここで分かる）。
   - 2 行目 `http://192.168.10.2/   <MAC>`、`bringing up the BBA ...` → `ready: the first SD request arms the SD card`。BBA が上がるまでの時間。
3. PC（PowerShell、`cd H:\OpenGDEmu-wt-tools\tools\netgd`）：
   - `py -3 -m netgd info` → 版・状態が出るか。`py -3 -m netgd --json info` の `guard` の `self_folders` に DC TOOLBOX のフォルダ（例 `/07`）があるか（**このフォルダが守られているか**）。
   - `py -3 -m netgd ls / -l` → 一覧。DC TOOLBOX のフォルダに保護の印（self）。
   - 小さい put：`Set-Content -Encoding ascii $env:TEMP\ngtools.txt 'netgd tools test'; py -3 -m netgd put $env:TEMP\ngtools.txt /NGTOOLS.TXT; py -3 -m netgd ls / -l`
     → `NGTOOLS.TXT` が 18 バイト前後で出るか。Dreamcast の画面の SD セッションの行。
   - （任意）`py -3 -m netgd get /NGTOOLS.TXT $env:TEMP\ngtools-back.txt` で読み戻し。
   - `py -3 -m netgd end` → Dreamcast の画面がリセットを求める表示になるか → Dreamcast をリセット → GDmenu。
   - 試験のファイル `/NGTOOLS.TXT` は残しておいてよい（消すときは次の機会に `py -3 -m netgd rm /NGTOOLS.TXT`）。DC TOOLBOX のフォルダを消す試験はしない（守られていなかったら本当に消える）。

## T5（任意）カードの `/NETGD/TOOLS/` から起動する

1. SD / VMU Manager（T4 の形で起動）で：
   `py -3 -m netgd mkdir /NETGD/TOOLS -p; py -3 -m netgd put H:\OpenGDEmu-wt-tools\tools\netgd-menu\build\tools\NGMGR.BIN /NETGD/TOOLS/NGMGR.BIN; py -3 -m netgd put H:\OpenGDEmu-wt-tools\tools\netgd-menu\build\tools\DCLOAD.BIN /NETGD/TOOLS/DCLOAD.BIN; py -3 -m netgd end` → リセット。
2. GDmenu → DC TOOLBOX → 一覧に `NETGD` が出ないこと → X：SD / VMU Manager・dcload-ip の行が `SD card   524788 bytes`／`SD card   23904 bytes` になり、下の行に `Y:Start the built-in copy`。
3. SD / VMU Manager で A：`Loading SD / VMU Manager from the SD card ...`（読む時間を記録）→ `from the SD card: /NETGD/TOOLS/NGMGR.BIN`、`524788 bytes  CRC-32 xxxxxxxx`。PC の値：
   `py -3 -c "import zlib;print('%08X' % zlib.crc32(open(r'H:\OpenGDEmu-wt-tools\tools\netgd-menu\build\tools\NGMGR.BIN','rb').read()))"` と同じか。T4 と同じく netgd-mgr が起動するか → `py -3 -m netgd info` → `end` → リセット。
4. DC TOOLBOX → X → SD / VMU Manager で **Y** → `the copy built into this menu` で起動するか。

## T6 SD / VMU Manager から DC Toolbox のメニューに戻る（Y を 1 秒、`feat/mgr-back`、2026-12-11）

仕組みは `tools/netgd-mgr/README_ja.md` の「DC Toolbox のメニューに戻る」。**T6a は実機で確認（LOG R256、フォルダ 02）。T6b〜d は実機未確認。** ファームは rstgrace（R242・R245）のまま（変えない）。

### 用意

- 新しい DC TOOLBOX：`H:\OpenGDEmu-wt-back\tools\netgd-menu\build\sd\dc-toolbox\`（`DC-Toolbox.cdi` 4,159,049 B、sha256 `fe79c941544e23bda5beabee7eab06e6327b981d65ef2b6a4755083a63cec06e`、`name.txt`、`NETGD-MGR.TAG`）。中の SD / VMU Manager（組み込みの `NGMGR.BIN`、542,612 B、sha256 `dc5f9c0f…`、`a30dd5f4` から）が Y の「戻る」を持つ。
- 入れ方（どちらか）：
  - **A（カードリーダー）**：今の DC TOOLBOX のフォルダ（例 `/02`、以下 `NN`）の `DC-Toolbox.cdi` を新しいものに上書きする。`name.txt`・`NETGD-MGR.TAG` はそのまま。
  - **B（BBA、CDI は変えない）**：今の Manager（GDmenu → DC TOOLBOX → X → SD / VMU Manager）で
    `cd H:\OpenGDEmu-wt-back\tools\netgd; py -3 -m netgd mkdir /NETGD/TOOLS -p; py -3 -m netgd put H:\OpenGDEmu-wt-back\tools\netgd-menu\build\tools\NGMGR.BIN /NETGD/TOOLS/NGMGR.BIN --overwrite; py -3 -m netgd end` → リセット。メニューはカードの `NGMGR.BIN` を組み込み版より先に使う（Tools の行が `SD card   542612 bytes`）。
- **注意 1**：カードに `/NETGD/TOOLS/NGMGR.BIN`（T5 の古いもの）があると、A の方法でも古い Manager が起動する（カードの方が先）。そのときは B で上書きするか、Tools で **Y**（組み込み版）で起動する。
- **注意 2**：`NETGD-MGR.TAG` があり IP.BIN の題名が `DC TOOLBOX` のフォルダが**ちょうど 1 つ**であること（R251 の `/07` のような古い写しが残っていると、どれが動いているか分からないので断る：`Back failed: 2 DC TOOLBOX folders: press RESET`）。確かめ方：Manager で `py -3 -m netgd --json info` の `guard.self_folders` と、そのフォルダの `py -3 -m netgd ls /NN`。
- 記録：TV に出た文字（特に 6 行目＝上から 6 行目の note）、Y を押してからメニューが出るまでの秒数、GDmenu が出たかどうか。

### T6a PC なしで戻る

1. 電源 → GDmenu → DC TOOLBOX → X → SD / VMU Manager → A（注意 1 なら Y）。
2. 見ること：15 行目に `hold Y 1 s: back to the DC Toolbox menu`。1 行目 `DC Toolbox - SD / VMU Manager 0.1.0  (standalone)`。
3. **Y を短く**（1 秒未満）押す → 何も起きないこと。**Y と A を一緒に** 2 秒押す → 何も起きないこと（A は質問が無いので何もしない）。
4. **Y だけを 1 秒以上**押し続ける → 6 行目 `Back to the DC Toolbox: looking for its folder ...` → `Back to the DC Toolbox (/NN) ...` → 画面が消えて再起動 → **DC TOOLBOX のメニューの一覧が出る**（期待）。GDmenu が出たら失敗（rstgrace が効かなかった：`52 82` から 8 秒を超えた、DC_RSTn が 2 回、など）。**黒い画面のまま**なら何秒待ったかと、本体の RESET で GDmenu に戻るかを記録。
   - 2026-12-11 の変更（`a30dd5f4`）：再起動の前に PC の接続を終わらせ、**網（BBA）を落としてから** `52 82`、そのあと割り込みを止めて `arch_menu`。`Back to the DC Toolbox (/NN) ...` が出てから再起動までに網を落とす時間が入る（rstgrace の 8 秒の外）。秒数を記録してほしい。
   - `Back failed (52 82 n refused): press RESET` と 15 行目 `Network off after a failed back: press RESET` が出たら：`52 82` が断られた（網はもう落ちている）。そのまま本体の RESET → GDmenu。この文と n を記録。
   - `Back refused: the PC is still busy, try again`：PC の接続が 3 秒で終わらなかった（何も触っていない）。PC のコマンドを止めてからもう一度 Y。
5. 出たメニューで X → SD / VMU Manager → A → もう一度 Y を 1 秒 → またメニュー（2 回目も同じか）。
6. 失敗の文が出て Manager に残ったときは、その文をそのまま記録（`no tagged DC TOOLBOX folder`、`2 DC TOOLBOX folders`、`no firmware position`、`SD session not armed (...)`、`52 82 n (/NN) refused, sense k`）。

### T6b PC がつないでいる（読むだけ）ときに戻る

1. T6a の 1 のあと、PC：`cd H:\OpenGDEmu-wt-back\tools\netgd; py -3 -m netgd info; py -3 -m netgd ls /`（SD セッションが ARM になる。書かない）。
2. Y を 1 秒 → メニューが出るか。PC で `py -3 -m netgd info` → つながらない（Dreamcast はもうメニュー）のが期待。

### T6c SD に書いたあと（戻らないのが正しい）

1. Manager で PC：`Set-Content -Encoding ascii $env:TEMP\ngback.txt 'netgd back test'; py -3 -m netgd put $env:TEMP\ngback.txt /NGBACK.TXT`。
2. Y を 1 秒 → 6 行目 `Back refused: SD written, press RESET instead`。**何も起きない**（再起動しない）こと。PC の `py -3 -m netgd ls /` がまだ通ること。
3. `py -3 -m netgd end` → 赤い「RESET THE DREAMCAST NOW」の画面。Y を 1 秒 → まだ断る（赤い画面のまま）。
4. 本体の RESET → GDmenu（今までどおり）→ DC TOOLBOX を選び直す。`/NGBACK.TXT` は残してよい（消すなら次の機会に `py -3 -m netgd rm /NGBACK.TXT`）。

### T6d dcload の下（今までの `end --exit` が壊れていないこと）

1. GDmenu → DC TOOLBOX → X → dcload-ip → A。PC：`cd H:\OpenGDEmu-wt-back\tools\netgd; py -3 -m netgd start --elf H:\OpenGDEmu-wt-back\tools\netgd-mgr\netgd-mgr.elf`。
2. 見ること：1 行目 `(dcload)`、15 行目 `dcload: 'netgd end --exit' on the PC ends it`。Y を 1 秒 → 6 行目 `dcload mode: no back here (PC: netgd end --exit)`、何も起きない。
3. `py -3 -m netgd end --exit` → dcload-ip の画面に戻るか（今までの動き）。終わったら PC の dc-tool-ip を Ctrl+C、本体をリセット。

## 記録してほしいことのまとめ

| 項目 | 見ること |
|------|----------|
| T1 | 一覧が出るか、時間、`fw` の版 |
| T2 | Tools メニューの 4 行、Information → B で戻る |
| T3 | `Starting dcload-ip` の CRC、dcload の画面の文字、ping、`dc-tool-ip -x` の結果 |
| T4 | `(standalone)`、BBA が上がる時間、`self_folders`、put・`end`・リセット |
| T5 | SD から読む時間、CRC が PC と同じか、Y で組み込み版 |
| T6 | Y を 1 秒でメニューが出るか（GDmenu でなく）、かかった秒数、短い押し・Y+A で何も起きないか、書いた後は断るか、dcload の下の `end --exit` |

失敗したときは、その画面の写真、最後に見えた文字、リセットで戻れたか（コントローラー／本体のボタン）。
