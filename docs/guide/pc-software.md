# パソコンソフトの使い方 / PC software

Dreamcast に BBA（ブロードバンドアダプタ）をつなぎ、PC から **SD カードのゲームフォルダ**と **VMU のセーブ**を操作するソフトの説明です。SD カードを抜き差しせずに、ゲームの追加・削除・名前の変更・番号の整理ができます。
How to manage the **game folders on the SD card** and the **VMU saves** from a PC, through the Dreamcast's BBA (Broadband Adapter), without taking the card out.

関連 / See also: [導入方法 / Installation](install.md) ・ [使い方 / Usage](usage.md) ・ [README](../../README.md) ・ [English](pc-software.en.md)

## 1. しくみ / How it works

Dreamcast で小さなサーバープログラム **netgd-mgr**（`tools/netgd-mgr`）を動かし、PC の `netgd`（コマンド、GUI、MCP サーバーの 3 つの形）がそれと LAN ケーブル越しに HTTP で話します。
A small server program, **netgd-mgr** (`tools/netgd-mgr`), runs on the Dreamcast, and the PC tool `netgd` (in three forms: command line, GUI and an MCP server) talks to it over the LAN cable with HTTP.

```
PC  ----- LAN ケーブル / LAN cable ----- BBA (Dreamcast) : netgd-mgr
192.168.10.1                              192.168.10.2
```

> [!NOTE]
> 実機で確認済みなのは、コマンド（ls / get / verify / send など）、netgd-mgr、送受信、VMU のバックアップと書き戻し、exe 版の基本操作（一覧・VMU の表示）です。GUI では、「GDmenu #」の列、番号の整理（「番号を指定」「下へ」。「詰める」はプレビューだけ）、VMU のアイコンと説明の表示、削除、ファームウェア更新の窓（同じ版で「何もしない」場合だけ）も確かめました（2026-12-09、LOG R245）。2026-12-15 の PC 用 zip の GUI では、イメージの送信（小さな GDI と、1.1 GiB の cue/bin。途中のキャンセルと再開も、R304・R305）と、VMU へのセーブの追加・削除・バックアップからの復元（予備の VMU、R309）を確かめました。MCP での VMU への書き込み・削除・書き戻しも予備の VMU で確認済みです（R308）。ファームウェア更新の窓から新しい版を書き込むところは**まだ実機で確かめていません**。SD カードに書き込むソフトなので、最初は**捨ててよいカード**で試し、ときどき PC でカードを `chkdsk` してください。
> Verified on hardware: the commands (ls / get / verify / send and so on), netgd-mgr, sending and fetching files, VMU backup and restore, and the exe's basic operations (listing, showing VMUs). In the GUI, the "GDmenu #" column, renumbering ("Move to number" and "Down"; "Close gaps" as a preview only), VMU icons and descriptions, deleting, and the firmware-update dialog (only the "same version, nothing to do" case) were also checked (2026-12-09, LOG R245). With the GUI of the 2026-12-15 PC zip: sending an image (a small GDI and a 1.1 GiB cue/bin, with cancel and resume; R304, R305) and adding, deleting and restoring saves on a VMU (a spare VMU; R309). Writing, deleting and restoring a VMU with MCP was checked on a spare VMU too (R308). Writing a new firmware version from the firmware-update dialog has **not yet been verified on hardware**. This software writes to your SD card, so try it first on a **card you can lose**, and run `chkdsk` on the card now and then.

## 2. 用意するもの / What you need

| もの / Item | 説明 / Notes |
|---|---|
| BBA | Dreamcast に付けるブロードバンドアダプタ / The Broadband Adapter on the Dreamcast |
| LAN ケーブル / A LAN cable | PC と BBA を直結します / PC connected straight to the BBA |
| PC のネットワーク設定 / PC network setting | その LAN ポートを `192.168.10.1`、サブネットマスク `255.255.255.0` に / Set that port to `192.168.10.1`, netmask `255.255.255.0` |
| Python 3.10 以上 | Windows は `py -3`。コマンドは標準ライブラリだけで動きます / Windows: `py -3`. The command line needs only the standard library |
| PySide6 | GUI を使うときだけ / Only for the GUI: `py -3 -m pip install PySide6` |
| `mcp` | MCP サーバーを使うときだけ / Only for the MCP server: `py -3 -m pip install "mcp>=2"` |
| DreamSDK の `dc-tool-ip` | dcload-ip と話す PC 側のツール / The PC side of dcload-ip |
| `netgd-mgr.elf`（と、できれば `netgd-mgr.cdi`）| DC TOOLBOX から起動するなら不要です。`netgd start` で送る場合は、Releases の `netgd-pc-windows.zip` に入っている `netgd-mgr.elf` を使うか、`tools/netgd-mgr` を DreamSDK でビルドします（`.\build.ps1`、`.\build.ps1 -Cdi`）。`netgd-mgr.cdi` は配布していません / Not needed when you start it from DC TOOLBOX. For `netgd start`, use the `netgd-mgr.elf` in `netgd-pc-windows.zip` on Releases, or build it from `tools/netgd-mgr` with DreamSDK (`.\build.ps1`, `.\build.ps1 -Cdi`). `netgd-mgr.cdi` is not distributed |
| dcload-ip | DC TOOLBOX に入っています（IP `192.168.10.2` 固定）。別の dcload-ip を使う場合は各自で用意し、GDmenu から起動できる形にします / Built into DC TOOLBOX (fixed IP `192.168.10.2`). To use another dcload-ip, supply it yourself as something GDmenu can start |

PySide6 を入れたくない、または Python のない PC で使いたいときは、GUI とコマンドを 1 つのフォルダにまとめた exe が作れます（§8）。
If you would rather not install PySide6, or the PC has no Python, you can build an exe folder with the GUI and the command (§8).

## 3. はじめて使う：netgd-mgr を Dreamcast で動かす / Starting netgd-mgr on the Dreamcast

Releases の `netgd-sd.zip` でカードを作った場合は、Dreamcast で **DC TOOLBOX → X → SD / VMU Manager** を選ぶのがいちばん簡単です（dcload-ip も `dc-tool-ip` も要りません）。そのほかに次の 2 つの起動のしかたがあります。
With a card made from `netgd-sd.zip` on Releases, the simplest way is **DC TOOLBOX → X → SD / VMU Manager** on the Dreamcast (no dcload-ip and no `dc-tool-ip` needed). There are also two other ways to start netgd-mgr.

### 3.1 dcload-ip から（`netgd start`）/ From dcload-ip (`netgd start`)

1. Dreamcast の電源を入れ、GDmenu から **dcload-ip** を起動します（画面に dcload-ip が出て待っている状態）。 / Power on the Dreamcast and start **dcload-ip** from GDmenu (leave it waiting on its screen).
2. PC で次を実行します。 / On the PC run:
   ```
   cd tools\netgd
   py -3 -m netgd start --pc-dir D:\games
   ```
   `netgd start` は、先に netgd-mgr がすでに動いていないか確かめ、いなければ `dc-tool-ip` を**裏で**起動して `netgd-mgr.elf` を送り、最大 20 秒待ちます。 / `netgd start` first checks whether netgd-mgr already answers; if not it starts `dc-tool-ip` **in the background**, sends `netgd-mgr.elf` and waits up to 20 seconds.
3. `--pc-dir` に指定したフォルダのあるドライブが、Dreamcast から `/pc/` として見えます。**送りたいゲームのイメージを同じドライブに置く**と、Dreamcast が直接読む速い経路で送れます（別のドライブや、空白や日本語を含むパスのファイルは、自動で HTTP で送ります）。 / The drive of the `--pc-dir` folder is what the Dreamcast sees as `/pc/`. **Put the game images on that same drive** for the fast path where the Dreamcast reads them directly (files on other drives, or with spaces or non-ASCII characters in the path, are sent over HTTP automatically).
4. `dc-tool-ip` はそのまま動き続けます。**強制終了しないでください**（Dreamcast の電源の入れ直しが必要になります）。ログは `%LOCALAPPDATA%\netgd\logs\` にあります。 / `dc-tool-ip` keeps running. **Do not kill it** (the Dreamcast would need a power cycle). Its logs are in `%LOCALAPPDATA%\netgd\logs\`.

`netgd-mgr.elf` と `dc-tool-ip` は、環境変数（`NETGD_MGR_ELF`、`DC_TOOL_IP`）、オプション（`--elf`、`--dc-tool`）、exe の隣のファイル、DreamSDK のフォルダの順に探します。
`netgd-mgr.elf` and `dc-tool-ip` are looked up through environment variables (`NETGD_MGR_ELF`, `DC_TOOL_IP`), the options (`--elf`, `--dc-tool`), files next to the exe, and the DreamSDK folder.

v2026.12.13 の `netgd-pc-windows.zip` では `netgd-mgr.elf` が `netgd` フォルダの外にあり、その版の `netgd.exe` / `netgd-gui.exe` は見つけられません（`no_elf`）。`netgd-mgr.elf` を `netgd.exe` と同じフォルダに移すか、`--elf` で指定してください。
In `netgd-pc-windows.zip` of v2026.12.13, `netgd-mgr.elf` sits outside the `netgd` folder, where that version of `netgd.exe` / `netgd-gui.exe` does not look (`no_elf`). Move `netgd-mgr.elf` next to `netgd.exe`, or name it with `--elf`.

### 3.2 SD カードから単体で / Standalone from the SD card

netgd-mgr を CDI にして SD の 1 つのフォルダに入れておくと、GDmenu から「NETGD MANAGER」として起動できます（dcload-ip は要りません）。この形では PC から HTTP でイメージを送ります。
Put netgd-mgr on the card as a CDI in its own folder and start it from GDmenu as "NETGD MANAGER" (no dcload-ip needed). In this form the PC sends images over HTTP.

PC からその CDI を SD に入れ、自分のフォルダに「消さない」目印を付けるコマンドがあります（先に 3.1 で netgd-mgr を動かしておきます）。
A command puts that CDI on the card and marks its own folder so it cannot be deleted (start netgd-mgr as in 3.1 first):

```
py -3 -m netgd install-mgr --slot 170
```

Dreamcast の画面に確認が出るので **A** を押します（60 秒以内。B か無回答なら何も書きません）。そのあと `netgd end` で終わり、Dreamcast をリセットすると、GDmenu から起動できるようになります。
The Dreamcast shows a prompt: press **A** (within 60 seconds; B or no answer writes nothing). Then `netgd end` and reset the Dreamcast, and it can be started from GDmenu.

## 4. コマンド（`netgd`）/ The command line (`netgd`)

PC のフォルダ `tools\netgd` で、`py -3 -m netgd <サブコマンド>` として使います（exe 版は `netgd.exe <サブコマンド>`）。共通のオプションは**サブコマンドの前**に書きます。
Run it from `tools\netgd` as `py -3 -m netgd <subcommand>` (the exe is `netgd.exe <subcommand>`). The common options go **before** the subcommand.

```
py -3 -m netgd info
py -3 -m netgd ls /
py -3 -m netgd send D:\games\mygame\game.gdi
py -3 -m netgd end
```

### 4.1 つなぐ・確かめる / Connecting

`info` は、版、SD 書き込みセッションの状態、いま出しているイメージ、空き容量、保護されているもの、VMU を表示します。答えがないときは、ケーブル・PC の IP・Dreamcast で netgd-mgr が動いているかを確かめます（§10）。
`info` shows the version, the SD write-session state, the mounted image, free space, protected items and VMUs. If there is no answer, check the cable, the PC's IP and that netgd-mgr is running (§10).

### 4.2 見る・送る・取る / Browsing, sending, getting

```
py -3 -m netgd ls / -l             # 大きさ・日時・イメージの状態つき / with sizes, dates and image state
py -3 -m netgd ls / --titles       # ゲーム名つき（遅い）/ with game titles (slow)
py -3 -m netgd send D:\games\mygame\game.gdi            # 空いている番号（02 から）へ / to the first free number, from 02
py -3 -m netgd send D:\games\mygame\game.gdi --slot 12  # 12 番のフォルダへ / into folder 12
py -3 -m netgd send D:\games\mygame\game.cdi --name SHMUP/MYGAME --title "My Game"
py -3 -m netgd get /02/game.gdi C:\temp\game.gdi         # SD から取り出す / fetch from the SD card
py -3 -m netgd get /02/game.gdi C:\temp\game.gdi --overwrite   # PC の同じ名前のファイルを置き換える / replace the PC file
py -3 -m netgd put notes.txt /02/notes.txt               # 普通のファイルを書く / write an ordinary file
py -3 -m netgd verify /02                                # 送ったフォルダを確かめる / check a sent folder
```

- **途中で止まっても、同じコマンドをもう一度実行すると続きから**送ります。終了コード 2 が「途中で止まった」の印です。 / **If a transfer stops, run the same command again and it continues.** Exit code 2 means "stopped midway".
- 送るときに、空き容量、断片化、保護されたフォルダへの上書きなどを先に確かめ、だめなら何も書きません。 / Before sending, free space, fragmentation and writes into protected folders are checked, and nothing is written if they fail.
- 速さは、おおよそ 0.5〜0.8 MB/s です（1 GB で 20〜40 分が目安）。 / Speed is roughly 0.5-0.8 MB/s (allow about 20-40 minutes per GB).
- **cue/bin を送る：** Redump の GD-ROM の `.cue` を渡すと、`.cue` が指す `.bin` もまとめて送ります（`.bin` はもとの名前のまま、`.cue` は最後に `disc.cue` として）。GDI に変換する必要はありません。カードに同じ名前で違う内容のファイルがあると、何も書かずに断ります。 / **Sending cue/bin:** pass a Redump GD-ROM `.cue` and the `.bin` files it names are sent with it (the `.bin` files keep their names, and the `.cue` goes last as `disc.cue`). No GDI conversion is needed. If the card already holds a file with the same name and different content, nothing is written.
  ```
  py -3 -m netgd send "D:\redump\My Game\My Game.cue" --slot auto
  ```
- **CCD・MDS・ISO を送る：** `.ccd`（`.img` が隣に必要、`.sub` は使いません）、`.mds`（`.mdf` が隣に必要）、自己起動用の `.iso` を渡すと、**PC の上で変換してから**送ります。CCD・MDS は CDI に（トラックの LBA はそのまま。2,448 バイトのセクタのサブチャンネルは捨てます）、ISO は中の ISO 9660 の情報で決めて、LBA 45000 から始まるもの（GD の形）は GD の cue の組に、MIL-CD の 2 つ目のセッションのものは CDI にします。変換したファイルはシステムの一時フォルダに作り、送り終わると消します。変換は毎回同じバイトになるので、途中で止まっても同じコマンドで続きから送れます（その都度変換し直します。大きいイメージでは数十秒〜数分）。カードに `.ccd` / `.mds` / `.iso` をそのまま置いてもファームは読みません。実機では未確認です（LOG R248）。 / **Sending CCD, MDS and ISO:** pass a `.ccd` (with its `.img` next to it; the `.sub` is not used), an `.mds` (with its `.mdf`) or a self-boot `.iso` and it is **converted on the PC** before it is sent. CCD and MDS become a CDI (every track keeps its LBA; the subchannel of 2,448-byte sectors is dropped); an ISO is placed by its own ISO 9660 data: one that starts at LBA 45000 (GD layout) becomes a GD cue set, one for the second session of a MIL-CD becomes a CDI. The converted files go into the system temp folder and are removed when the send ends. The conversion gives the same bytes every time, so an interrupted send continues with the same command (it converts again; tens of seconds to minutes for a large image). The firmware does not read `.ccd` / `.mds` / `.iso` files copied onto the card as they are. Not yet verified on hardware (LOG R248).
  ```
  py -3 -m netgd send "D:\images\My Game\My Game.ccd" --slot auto
  py -3 -m netgd convert "D:\images\My Game\My Game.mds" E:\05     # Dreamcast なしで変換だけ（カードリーダー用）/ convert only, no Dreamcast (for a card reader)
  ```

### 4.3 名前の変更・削除 / Renaming and deleting

```
py -3 -m netgd mv /12 /13          # フォルダの番号を変える / renumber a folder
py -3 -m netgd mkdir /TEST
py -3 -m netgd rm /13 -r           # フォルダごと削除（確認あり）/ delete a folder (asks first)
py -3 -m netgd rm /13 -r -y        # 確認なし / without asking
```

- 次のものは**変更も削除もできません**（Dreamcast 側で必ず断ります）：ルート、`NETGD.BIT`、`NETGD.OGF`、フォルダ `01`（メニュー）とその中、**いま出しているイメージのフォルダ**、netgd-mgr 自身のフォルダ。 / These **cannot be changed or deleted** (the Dreamcast always refuses): the root, `NETGD.BIT`, `NETGD.OGF`, folder `01` (the menu) and its contents, **the folder of the image currently in use**, and netgd-mgr's own folder.
- 64 個を超えるファイルの再帰削除と、`GDEMU.ini` の書き換え（`put ... --force`）は、Dreamcast の画面で **A** を押すまで実行されません。 / Recursive deletes of more than 64 files, and rewriting `GDEMU.ini` (`put ... --force`), wait for **A** on the Dreamcast.
- 番号を変えたあとは、GDmenu の一覧と合っているか確認してください（[使い方 §3](usage.md#3-gdmenu-でゲームを選ぶ--choosing-a-game-in-gdmenu)）。 / After renumbering, make sure it still matches GDmenu's list (see [Usage §3](usage.md#3-gdmenu-でゲームを選ぶ--choosing-a-game-in-gdmenu)).

### 4.4 終わるとき：セッションの終了とリセット / Ending: close the session and reset

最初に SD を操作すると、Dreamcast 側で「SD 書き込みセッション」が始まります（最大 600 秒、使っている間は自動で延びます）。**終わったら必ず**次を行います。
The first SD operation opens an "SD write session" on the Dreamcast (up to 600 seconds, extended automatically while you work). **When you are done, always:**

```
py -3 -m netgd end
```

そのあと、Dreamcast の画面が赤くなったら **Dreamcast をリセット**してください。GDEMU がカードを読み直し、新しいフォルダが GDmenu に出ます。何も書かなかったとき（`ls`・`df`・`get` だけ）は、画面は赤くならず、リセットは要りません。
Then, when the Dreamcast screen turns red, **reset the Dreamcast** so GDEMU reads the card again and the new folders show up in GDmenu. If nothing was written (only `ls`, `df`, `get`), the screen does not turn red and no reset is needed.

`end` のあとで続けて作業したいとき、または「`rearm_needed`」「`session_ended`」と言われたときは、`py -3 -m netgd arm` で始め直します。
To continue after `end`, or if you see `rearm_needed` / `session_ended`, start again with `py -3 -m netgd arm`.

### 4.5 コマンドの早見表 / CLI reference

共通オプション / Common options（サブコマンドの前に / before the subcommand）:

| オプション / Option | 意味 / Meaning |
|---|---|
| `--host IP` | Dreamcast の IP。既定 `192.168.10.2`（環境変数 `NETGD_HOST`）/ Dreamcast IP, default `192.168.10.2` (env `NETGD_HOST`) |
| `--port N` | ポート（環境変数 `NETGD_PORT`）/ port (env `NETGD_PORT`) |
| `--timeout 秒 / sec` | 通信のタイムアウト（既定 30）/ network timeout (default 30) |
| `--retries N` | 失われた要求や壊れた範囲の再試行（既定 3）/ retries of a dropped request or bad range (default 3) |
| `--put-inflight N` | アップロードで、返事を待たずに送る範囲の数。`1` で 1 つずつ（`NETGD_PUT_INFLIGHT`）/ ranges sent without waiting for the reply; `1` = one at a time |
| `--lang ja\|en` | 表示の言語（`NETGD_LANG`）/ message language (env `NETGD_LANG`) |
| `--json` | 機械向けの出力 / machine-readable output |
| `-q`, `--quiet` | 進み具合を出さない / no progress display |
| `--version` | 版を表示 / show the version |

サブコマンド / Subcommands:

| コマンド / Command | 内容 / What it does |
|---|---|
| `start [--elf F] [--dc-tool F] [--pc-dir D] [--wait 秒] [--no-ping]` | netgd-mgr を探す、いなければ dcload-ip の下で起動 / find netgd-mgr, or start it under dcload-ip |
| `info` | 版・セッション・イメージ・空き・VMU / version, session, image, free space, VMUs |
| `send IMAGE [--slot N\|auto \| --name 名前] [--title T] [--art 絵] [--mode new\|resume\|overwrite] [--via auto\|http\|pc] [--allow-fragmented] [--no-verify]` | `.gdi` / `.cdi` / Redump の `.cue` を SD に書く（続きから再開可）。`.ccd` / `.mds` / `.iso` は PC で変換してから / write a `.gdi`, `.cdi` or Redump `.cue` (resumable); a `.ccd` / `.mds` / `.iso` is converted on the PC first |
| `convert IMAGE OUTDIR [--force]` | Dreamcast なしで `.ccd` / `.mds` / `.iso` を OUTDIR に `disc.cdi`、または GD の cue の組（`disc.cue`・`track01.bin`・`track02.raw`・`track03.iso`）と `name.txt` に変換する（カードリーダーで入れる人向け）/ offline, no Dreamcast: convert a `.ccd` / `.mds` / `.iso` into `disc.cdi`, or a GD cue set, plus `name.txt` in OUTDIR (for card-reader users) |
| `install-mgr [CDI] [--slot N\|auto \| --name 名前 \| --untag /NN]` | netgd-mgr を SD に入れて自分のフォルダに目印を付ける / put netgd-mgr on the card and mark its folder |
| `ls [PATH] [-l] [--titles]` | 一覧 / list a folder |
| `get REMOTE [LOCAL]` | SD から取り出す / download |
| `put LOCAL REMOTE [--overwrite] [--force]` | SD へ書く（`--force` は `GDEMU.ini` だけ）/ upload (`--force` only for `GDEMU.ini`) |
| `rm PATH [-r] [-y] [--force]` | 削除 / delete |
| `mv SRC DST [--overwrite] [--force]` | 名前の変更・移動 / rename or move |
| `mkdir PATH [-p]` | フォルダを作る / create a folder |
| `verify PATH [--crc32 XXXXXXXX]` | イメージのフォルダを `NETGD.MF` と照合、またはファイルの CRC-32 / check an image folder against `NETGD.MF`, or a file's CRC-32 |
| `df [--exact]` | 空き容量（`--exact` は FAT を数え直す。遅い）/ free space (`--exact` recounts the FAT; slow) |
| `arm` | SD 書き込みセッションを始め直す / start the write session again |
| `end [--abort] [--exit]` | セッションを終える。`--abort` は転送を止める、`--exit` は dcload に戻る / end the session; `--abort` stops a transfer, `--exit` returns to dcload |
| `vmu ls [SLOT]` | VMU の一覧 / list VMUs or a VMU's files |
| `vmu pull SLOT [NAME] [-o OUT] [--fmt dci\|raw]` | VMU 丸ごと（`.bin`）か 1 ファイルを保存 / save the whole VMU or one file |
| `vmu backup [SLOT ...] [--dir D]` | 挿さっている VMU を全部バックアップ / back up every VMU present |
| `vmu restore SLOT IMAGE.bin [-y] [--dir D]` | VMU に丸ごと書き戻す / restore a whole image |
| `vmu push SLOT FILE [--overwrite] [--dir D]` | セーブを 1 つ追加 / add one save |
| `vmu rm SLOT NAME [-y] [--dir D]` | セーブを 1 つ削除 / delete one save |
| `vmu copy SRC DST [NAME ...] [--dir D]` | Dreamcast の中で VMU から VMU へコピー（コピー禁止は断る）/ copy VMU to VMU on the Dreamcast (copy-protected saves refused) |

終了コード / Exit codes: `0` 成功 / success、`1` 失敗 / failure、`2` 途中で止まった（同じコマンドで再開）/ stopped midway (rerun to resume)、`3` 確認で「いいえ」/ answered "no".

## 5. VMU（セーブデータ）/ VMUs (save data)

VMU のスロットは `a1`〜`d2`（コントローラ A〜D とそのスロット 1・2）です。
VMU slots are `a1`-`d2` (controller ports A-D, slot 1 or 2).

```
py -3 -m netgd vmu ls                  # 挿さっている VMU / VMUs present
py -3 -m netgd vmu ls a1               # a1 のセーブの一覧 / saves on a1
py -3 -m netgd vmu backup              # 全部バックアップ / back up all
py -3 -m netgd vmu pull a1 -o a1.bin   # a1 を丸ごと保存 / save a1 whole
py -3 -m netgd vmu restore a1 a1.bin   # 書き戻し / restore
```

- **書き込み前の自動バックアップ：** VMU に書く前（書き戻し・追加・削除）に、PC がその VMU を丸ごとバックアップします（既定の置き場所 `%LOCALAPPDATA%\netgd\vmu-backup`、`NETGD_BACKUP_DIR` か `--dir` で変更）。 / **Automatic backup before writes:** before any write (restore, add, delete) the PC saves the whole VMU (default folder `%LOCALAPPDATA%\netgd\vmu-backup`, change it with `NETGD_BACKUP_DIR` or `--dir`).
- **Dreamcast で A：** VMU への書き込み・削除・書き戻しは、Dreamcast の画面に出る確認で **A** を押したときだけ実行されます（B か 60 秒で取り消し、何も変わりません）。待っている間に VMU を抜き差しすると、A を押しても書かれません。 / **A on the Dreamcast:** VMU writes, deletes and restores run only after you press **A** on the prompt (B or 60 seconds cancels with no change). If you swap the VMU while waiting, A does not write.
- コピー禁止のセーブは、VMU から VMU へのコピーは断られますが、PC へのバックアップと書き戻しはできます。 / Copy-protected saves are refused for VMU-to-VMU copy, but can be backed up to the PC and restored.
- 実機で、書き込み・削除・書き戻しがバイト単位で一致することを確認しました。 / Write, delete and restore were verified byte-identical on hardware.

## 6. GUI（NetGD マネージャー）/ The GUI (NetGD Manager)

```
cd tools\netgd
py -3 -m pip install PySide6        # 1 回だけ / once
py -3 -m netgd.gui                  # 起動 / start
py -3 -m netgd.gui --demo           # 疑似 Dreamcast で画面だけ試す（ネットワーク不要）/ try the window with a fake Dreamcast (no network)
```

オプション / Options: `--host IP`、`--lang ja|en`、`--theme system|light|dark`。
Options: `--host IP`, `--lang ja|en`, `--theme system|light|dark`.

### 6.1 つなぐ / Connecting

- 上の「接続バー」に Dreamcast の IP（既定 `192.168.10.2`）があります。 / The top connection bar holds the Dreamcast IP (default `192.168.10.2`).
- netgd-mgr がすでに動いていれば **「接続」**、dcload-ip の画面で待っているときは **「起動 (dc-tool-ip)」** を押します。 / If netgd-mgr already runs, press **Connect**; if the Dreamcast is waiting in dcload-ip, press **Start (dc-tool-ip)**.
- 状態表示に「ARM: 書き込み可」と出れば、SD に書けます。 / "ARM: writable" means the SD card can be written.
- 終わるときは **「セッション終了 / リセット」** を押し、出てくる案内のとおりに **Dreamcast のリセットボタン**を押します（赤い画面が目印）。 / When done press **End session / Reset**, then press the **Dreamcast's reset button** as the dialog says (the red screen is the cue).

### 6.2 SD カード（左）/ The SD card (left)

- 番号フォルダが番号順に並び、ゲーム名、大きさ、SD の空きが出ます。保護された項目は灰色に錠前のアイコンで、名前の変更も削除もできません。 / Numbered folders are listed in order with the game title, size and free space. Protected items are grey with a lock icon and cannot be renamed or deleted.
- **ドラッグ＆ドロップ：** エクスプローラーから `.gdi` / `.cdi` / `.cue`（`.ccd` / `.mds` / `.iso` は PC で変換してから）を一覧に落とすと送ります。フォルダの上に落とせばそのフォルダへ、空いている所に落とせば次の空き番号へ。GDI はトラックファイルも一緒に送ります。送る前に大きさと予想時間が出ます。 / **Drag and drop:** drop a `.gdi` / `.cdi` / `.cue` (or a `.ccd` / `.mds` / `.iso`, converted on the PC first) from Explorer onto the list to send it — onto a folder to use that folder, onto empty space for the next free number. A GDI's track files go with it. Size and estimated time are shown first.
- **右クリック：** 名前の変更、削除、新しいフォルダ、PC にダウンロード、検証（CRC）。削除の前に、消すものの一覧と、保護されていて消さないものが出ます。 / **Right-click:** rename, delete, new folder, download to PC, verify (CRC). Before a delete, the list of what will go (and what is protected and stays) is shown.
- **転送バー（下）：** 進み具合、速さ、残り時間が出ます。「キャンセル」で止め、「再開」で続きから送ります。転送が終わったときにウィンドウが前面にないと、Windows の通知でも知らせます（設定で切れます）。 / **Transfer bar (bottom):** progress, speed and time left. Cancel stops it and Resume continues. If the window is in the background when a transfer ends, a Windows notification appears (can be turned off in Settings).

### 6.3 「GDmenu #」の列 / The "GDmenu #" column

GDmenu は「何番目か」でゲームを選ぶので（[使い方 §3](usage.md#3-gdmenu-でゲームを選ぶ--choosing-a-game-in-gdmenu)）、番号フォルダが GDmenu の何番目になるかをこの列で確かめられます。
GDmenu chooses by position ([Usage §3](usage.md#3-gdmenu-でゲームを選ぶ--choosing-a-game-in-gdmenu)), and this column shows which GDmenu position each numbered folder gets.

| 表示 / Shown | 意味 / Meaning |
|---|---|
| `3` | GDmenu の 3 番目（番号どおり）/ third in GDmenu (matches the number) |
| `4  (≠06)`（黄色）/ (yellow) | フォルダ 06 だが 4 番目に起動される / folder 06 is booted as the 4th |
| `スキップ / skip`（灰色）/ (grey) | イメージが無く、数えられない / no image, so not counted |
| `重複 / duplicate`（赤）/ (red) | `08` と `008` のように同じ番号が 2 つあり、先の方だけが使われる / two names for one number (like `08` and `008`); only the first is used |

実機で確認しました（2026-12-09、LOG R245：列の値が Dreamcast 側の位置の表と一致）。計算はファームウェアと同じ規則の移植です。PC からは見分けられない壊れたフォルダがあるときは、Dreamcast の netgd-menu の表示が正です。
Verified on hardware (2026-12-09, LOG R245: the column matched the position table on the Dreamcast side). It ports the firmware's counting rules. When a folder is broken in a way the PC cannot see, netgd-menu's list on the Dreamcast is the truth.

### 6.4 番号の整理 / Renumbering folders

SD の上の **「番号の整理...」**（英語表示では “Renumber...”、ダイアログは “Renumber folders”。右クリックにもあります。「ARM」中だけ）で、番号の空きを詰めたり、順番を入れ替えたりできます。
**"Renumber..."** above the SD list (the dialog is titled "Renumber folders"; also in the right-click menu; only while armed) lets you close gaps or reorder.

- **詰める** — 空き番号をなくします（`02, 03, 05, 09` → `02, 03, 04, 05`）。 / **Close gaps** — closes gaps (`02, 03, 05, 09` → `02, 03, 04, 05`).
- **上へ / 下へ** — 隣のフォルダと入れ替えます。 / **Up / Down** — swap with the neighbour.
- **番号を指定...** — 空いている番号へ。使われていれば、そこから順にずらします。 / **Move to number...** — move to a free number; if taken, the folders in between shift along.
- 表には「現在 → 変更後」と「GDmenu # の前 → 後」が出ます。変わらないうちは「実行...」を押せません（「やり直す」で計画を最初に戻せます）。 / The table shows "now → after" and "GDmenu # before → after"; "Run..." stays disabled until something changes ("Start over" resets the plan).
- `01` と保護されたフォルダは動かしません。 / `01` and protected folders are not moved.
- 実行の途中で止まったときは、次に「番号の整理...」を開くと「続きを実行 / 元に戻す / 記録を破棄」を聞かれます（記録は `%APPDATA%\netgd\renumber-*.json`）。 / If it stops midway, opening "Renumber..." again offers "Finish it / Undo / Forget it" (the journal is `%APPDATA%\netgd\renumber-*.json`).
- 終わったら、セッション終了 → Dreamcast のリセットで新しい番号が読まれます。 / Afterwards end the session and reset the Dreamcast so the new numbers are read.

実機では試験用のフォルダで「番号を指定」と「下へ」を実行し、名前の変更が期待どおりで、ほかのフォルダが変わらないことを確かめました（2026-12-09、LOG R245）。「詰める」はプレビューだけで、実行していません。**捨ててよいカードで先に試してください。** On hardware, "Move to number" and "Down" were run on test folders: only the expected renames happened and no other folder changed (2026-12-09, LOG R245). "Close gaps" was only previewed, not run. **Try it on a spare card first.**

### 6.5 VMU（右）/ VMUs (right)

- スロット A1〜D2 と、選んだ VMU のセーブが並びます。各セーブの**アイコン**（動くアイコンは選んでいる間アニメーション）、名前、ブロック数、コピー禁止、説明が出ます。 / Slots A1-D2 and the selected VMU's saves are listed, with each save's **icon** (animated while selected), name, block count, copy-protect flag and description.
- 「PC にバックアップ」、「バックアップから復元...」、「セーブを追加」、「ファイルを削除...」。書き込む操作は、確認のあと Dreamcast の **A** を待ちます（「Dreamcast で A を押してください」）。 / "Back up to PC", "Restore backup...", add a save, "Delete file...". Writes wait for **A** on the Dreamcast after your confirmation.
- 書き込みの前に、その VMU の今の中身を必ず PC に保存します。 / The VMU's current contents are always saved to the PC before a write.
- アイコンと説明の表示は実機で確認しました（2026-12-09、LOG R245）。2026-12-15 の PC 用 zip の GUI で、予備の VMU へのセーブの追加・削除・バックアップからの復元も確認しました（LOG R309）。 / Icons and descriptions were verified on hardware (2026-12-09, LOG R245). Adding, deleting and restoring saves on a spare VMU with the GUI of the 2026-12-15 PC zip were verified too (LOG R309).

### 6.6 ファームウェアの更新 / Firmware update

メニュー **「ファイル → ファームウェア更新...」** で、NetGD のファームウェアを BBA 経由で入れ替える窓が開きます（`netgd-ogfput` を使います）。
**File → Firmware update...** opens a dialog that replaces NetGD's firmware over the BBA (it uses `netgd-ogfput`).

1. 更新ファイル（`.ogf`）を選びます。形式と CRC を PC で先に検査し、だめなら理由を赤字で出して「開始」できません。 / Choose the update file (`.ogf`). It is checked on the PC first; if bad, the reason is shown in red and Start is disabled.
2. `netgd-ogfput.elf`（`tools/netgd-ogfput` を DreamSDK でビルド）と `dc-tool-ip` の場所を設定に覚えさせます。 / Point Settings at `netgd-ogfput.elf` (build `tools/netgd-ogfput` with DreamSDK) and `dc-tool-ip`.
3. 画面の案内に従います：GDmenu で dcload-ip を起動 → 転送と確認 → 書き込み（**電源を切らない**）→ Dreamcast で **A を長押し**。 / Follow the on-screen steps: start dcload-ip in GDmenu → transfer and verify → writing (**do not power off**) → hold **A** on the Dreamcast.
4. netgd-mgr とつながっているときは、先にセッションを終えて dcload-ip に戻します（同時には動かせません）。 / If netgd-mgr is connected, the session is ended first and you return to dcload-ip (they cannot run together).

- **最初の 1 回は、「詰めた」`NETGD.OGF` を PC で SD に置いて電源を入れておく必要があります**（[導入方法 §11](install.md#11-あとの更新--updating-later)）。 / **The first time, a "filled" `NETGD.OGF` must already be on the card** ([Installation §11](install.md#11-あとの更新--updating-later)).
- 常駐部そのものや ERASE はこの窓からはできません。 / The resident and ERASE cannot be done from this dialog.
- 実機では、この窓から「同じ版なので何もしない」（`The drive already runs this firmware. Nothing to do.`）まで確かめました（2026-12-09、LOG R245）。**新しい版をこの窓から書き込むところは、まだ実機で試していません**（コマンドラインの `netgd-ogfput` での書き込みは実機で確認済み）。 / On hardware this dialog was run up to "same version, nothing to do" (`The drive already runs this firmware. Nothing to do.`; 2026-12-09, LOG R245). **Writing a new version from this dialog has not yet been tried on hardware** (writing with the command-line `netgd-ogfput` has been).

## 7. 表示の言語とダークモード / Language and dark mode

- **言語：** メニュー「言語」で 日本語 / English を選ぶと、再起動なしで切り替わります（設定に保存）。コマンドは `--lang en`（または `NETGD_LANG=en`）。 / **Language:** the Language menu switches Japanese / English immediately (and is saved). On the command line use `--lang en` or `NETGD_LANG=en`.
- **配色：** メニュー「表示」で「テーマ: システムに合わせる」（既定。Windows のライト / ダークに従う）、「テーマ: ライト」、「テーマ: ダーク」から選べます（設定の窓では「システムに合わせる / ライト / ダーク」）。その起動だけなら `--theme dark`。 / **Theme:** the View menu offers "Theme: follow the system" (default; follows Windows light/dark), "Theme: light" and "Theme: dark" (in Settings: "Follow the system / Light / Dark"). For one run only use `--theme dark`.
- 設定は `%APPDATA%\netgd\gui.json` に保存されます（メニュー「ファイル → 設定...」でも変更できます）。 / Settings are stored in `%APPDATA%\netgd\gui.json` (also editable under File → Settings...).

## 8. exe にする（Python のない PC 用）/ Building an exe (for PCs without Python)

PyInstaller で GUI（`netgd-gui.exe`）とコマンド（`netgd.exe`）を **1 つのフォルダ**にまとめます（約 60〜70 MB）。作る PC にだけ、Python（`py -3`）、PySide6、PyInstaller が要ります。
PyInstaller can bundle the GUI (`netgd-gui.exe`) and the command (`netgd.exe`) into **one folder** (about 60-70 MB). Only the building PC needs Python (`py -3`), PySide6 and PyInstaller.

```
powershell -ExecutionPolicy Bypass -File tools\netgd\packaging\build_exe.ps1
```

できあがりは `tools\netgd\dist\netgd\` です。**フォルダごと**配ってください（exe だけ取り出しても動きません）。`netgd-mgr.elf`、`netgd-mgr.cdi`、`dc-tool-ip.exe` を exe の隣に置くと、自動で見つけます。実機の netgd-mgr を相手に動作確認済みです。MCP サーバーだけは、これまでどおり `py -3` で動かします。
The result is `tools\netgd\dist\netgd\`. **Distribute the whole folder** (the exes do not work alone). Put `netgd-mgr.elf`, `netgd-mgr.cdi` and `dc-tool-ip.exe` next to the exe and they are found automatically. It has been checked against a real netgd-mgr. Only the MCP server still runs with `py -3`.

## 9. MCP サーバー（AI アシスタントから使う）/ The MCP server (for AI assistants)

Claude Code や Antigravity のような MCP に対応した AI アシスタントから、同じ操作ができます。`py -3 -m netgd.mcp` で起動します。設定のしかたと、安全のための決まり（破壊的な操作は先にプレビューを見せ、了承を得てから実行する、PC のファイルは許可したフォルダの中だけ、など）は [`tools/netgd/mcp/README_ja.md`](../../tools/netgd/mcp/README_ja.md)（日本語）にあります。
MCP-capable AI assistants such as Claude Code or Antigravity can do the same operations. Start it with `py -3 -m netgd.mcp`. Setup and the safety rules (destructive operations show a preview first and run only after approval; PC files only inside allowed folders; ...) are in [`tools/netgd/mcp/README_ja.md`](../../tools/netgd/mcp/README_ja.md) (Japanese).

- 「`NETGD_MCP_ROOTS`」には、ゲームイメージと作業用の専用フォルダだけを指定してください。 / Set `NETGD_MCP_ROOTS` to dedicated game-image and work folders only.
- 破壊的なツールを**自動許可にしないでください**。 / Do **not** auto-approve the destructive tools.

## 10. うまくいかないとき / Troubleshooting

| 症状 / Symptom | 対処 / What to do |
|---|---|
| つながらない、タイムアウト / Cannot connect, timeouts | LAN ケーブル、PC の IP が `192.168.10.1/255.255.255.0` か、Dreamcast で netgd-mgr（または dcload-ip）が動いているかを確かめる。IP を変えたなら `--host`。続くときは `end` して Dreamcast をリセット / Check the cable, that the PC is `192.168.10.1/255.255.255.0`, and that netgd-mgr (or dcload-ip) is running; use `--host` if you changed the IP; if it persists, `end` and reset the Dreamcast |
| `start` が失敗する / `start` fails | Dreamcast が dcload-ip の画面で待っているか、`dc-tool-ip` と `netgd-mgr.elf` が見つかるか（§3.1）。古い `dc-tool-ip` が残っていると新しい接続を邪魔することがあります / Is the Dreamcast waiting in dcload-ip, and are `dc-tool-ip` and `netgd-mgr.elf` found (§3.1)? A leftover old `dc-tool-ip` can block a new connection |
| 「`rearm_needed`」「`session_ended`」/ `rearm_needed` / `session_ended` | セッションが切れた。`py -3 -m netgd arm` で始め直す（`send` は 1 回だけ自動でやり直します）/ The session lapsed; run `netgd arm` (`send` retries once by itself) |
| 「保護されています」/ "protected" | そのフォルダ・ファイルは変更できない（§4.3）。`--force` でも変えられません / It cannot be changed (§4.3), not even with `--force` |
| 送信が途中で止まった（終了コード 2）/ A send stopped (exit code 2) | 同じコマンドをもう一度。netgd-mgr を起動し直したときは、途中のファイルの頭からになることがあります / Run the same command again; after restarting netgd-mgr the current file may restart from its beginning |
| 「`exists`」「`different_disc`」 | 同じ名前で内容の違うファイルがカードにある。置き換えるなら `--mode overwrite` / A file with the same name but different content is on the card; use `--mode overwrite` to replace it |
| 空き容量が足りない、断片化している / Not enough space, fragmented | `df` で確認する。断片化で断られたときは `--allow-fragmented`（連続した空きが取れなくても書く指定。細切れのトラックは読めますが、この指定そのものは実機で細かく確かめていません）/ Check with `df`; if fragmentation is the reason, `--allow-fragmented` writes even without contiguous space (fragmented tracks are readable, but the option itself has not been examined closely on hardware) |
| Dreamcast の A を押すのが間に合わなかった / Too slow pressing A | 60 秒で時間切れ。もう一度実行して、画面を見ながら A を押す / It times out after 60 seconds; run it again and press A while watching the screen |
| 終わったのに GDmenu に新しいゲームが出ない / New games missing in GDmenu | `end` のあと Dreamcast をリセットしたか。番号が飛んでいたり、一覧を内蔵した GDmenu なら一覧の作り直しが要ることがあります（[使い方 §3](usage.md#3-gdmenu-でゲームを選ぶ--choosing-a-game-in-gdmenu)）/ Did you reset the Dreamcast after `end`? With gaps in numbering, or a GDmenu with a built-in list, you may need to rebuild the list ([Usage §3](usage.md#3-gdmenu-でゲームを選ぶ--choosing-a-game-in-gdmenu)) |
| カードがおかしくなった気がする / The card seems damaged | PC でカードを `chkdsk` する。電源断の試験（650 か所あまり）はホスト上の模擬で FAT が壊れないことを確かめたもので（ログ R233）、実機でのカードの `chkdsk` はまだ行っていません。ときどき確かめてください / Run `chkdsk` on the card from a PC. The power-cut sweeps (650+ cut points) were host simulations that kept the FAT consistent (log R233); a `chkdsk` of a card after real-hardware use has not been done yet, so check now and then |
| GUI が起動しない / The GUI will not start | PySide6 が入っていない（導入コマンドが表示されます）/ PySide6 is missing (the install command is printed) |

## 11. もっと詳しく / More detail

- コマンドと Python からの使い方：[`tools/netgd/README_ja.md`](../../tools/netgd/README_ja.md)（日本語）/ commands and Python use (Japanese)
- GUI：[`tools/netgd/README_gui_ja.md`](../../tools/netgd/README_gui_ja.md)（日本語）/ the GUI (Japanese)
- Dreamcast 側のサーバー：[`tools/netgd-mgr/README_ja.md`](../../tools/netgd-mgr/README_ja.md)（日本語）/ the Dreamcast-side server (Japanese)
- BBA で GDI / CDI を書く別の経路（`netgd-send` + `netgd-recv`）：[README の §8](../../README.md#8-bba-で-sd-カードにゲームを書く--writing-games-to-the-sd-card-over-the-bba) / the older route for writing GDI/CDI over the BBA: [README §8](../../README.md#8-bba-で-sd-カードにゲームを書く--writing-games-to-the-sd-card-over-the-bba)
