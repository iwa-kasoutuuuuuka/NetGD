# 使い方 / Using it with the Dreamcast

NetGD を入れた GDEMU 6.0 を、Dreamcast で日常的に使うときの説明です。入れ方は [導入方法](install.md)、PC からの操作は [パソコンソフト](pc-software.md) にあります。
How to use a GDEMU 6.0 running NetGD in everyday play. Installing is in the [installation guide](install.md); managing the card from a PC is in the [PC software guide](pc-software.md).

[English](usage.en.md)

> [!NOTE]
> NetGD は実験的なソフトウェアで、**ホームブリュー（自作ソフト）向け**です。ここに書いてある動作の多くは GDEMU 6.0 + Dreamcast の実機で確かめたものですが、すべてではありません。コードや仕様から書いたことは「コード・仕様による」、確かめていないことは「実機未確認」と書いています。
> NetGD is experimental software **for homebrew**. Much of what is described here was checked on a real GDEMU 6.0 and Dreamcast, but not all of it. Statements taken from the code or the specification are marked "per the code/spec", and anything not checked is marked "not yet verified on hardware".

## 1. SD カードの中身 / What goes on the SD card

```
(SD のルート / card root)
  NETGD.BIT      FPGA ビットストリーム（必須）/ the FPGA bitstream (required)
  NETGD.OGF      （任意）ファームウェアの更新ファイル / (optional) firmware update file
  GDEMU.ini      （任意）設定 / (optional) settings
  01/            電源投入で起動するもの（GDmenu など）/ booted at power-on (e.g. GDmenu)
  02/            ゲーム 1 / game 1: game.gdi + track files
  03/            ゲーム 2 / game 2
  ...
```

- カードは **FAT32** です。 / The card is **FAT32**.
- ゲームのフォルダ名は **2〜4 桁の数字**（`01`〜`9999`、先頭の 0 は付けても付けなくても可）です。 / Game folder names are **2-4 digit numbers** (`01`-`9999`; leading zeros optional).
- 1 つのフォルダに入れるイメージは **1 つ**だけにします。複数あるときの優先は `.gdi`、なければ `.cdi`、なければ `.cue` です。 / Put **one** image in each folder. If several are present the order is `.gdi`, then `.cdi`, then `.cue`.
- トラックのファイルは長い名前でも、カード上で細切れ（断片化）になっていても読めます。 / Track files with long names, or fragmented on the card, are fine.
- フォルダに `name.txt`（1 行の題名）を置くと、PC ソフトや一部のメニューが題名として使います。なくても構いません。 / A one-line `name.txt` in a folder is used as the title by the PC software and some menus; it is optional.
- GDmenu、IP.BIN、ゲームのデータは**各自で用意**します。このプロジェクトにも、この説明書にも含まれません。 / You **supply** GDmenu, IP.BIN and the game data yourself; they are not part of this project or this guide.

### 対応するイメージの形式 / Supported image formats

| 形式 / Format | 対応 / Support | 備考 / Notes |
|---|---|---|
| GDI（`.gdi` + トラックファイル）/ GDI | 対応 / Yes | 2048 バイトと 2352 バイトのトラック / 2048- and 2352-byte tracks |
| CDI（`.cdi`）/ CDI | 対応 / Yes | MIL-CD（Mode 2）。GDmenu 自身も MIL-CD の CDI です / MIL-CD (Mode 2); GDmenu itself is a MIL-CD CDI |
| Redump の cue/bin（GD-ROM）/ Redump cue/bin (GD-ROM) | 対応 / Yes | 変換せずにそのまま置けます。`.cue` と、`.cue` が指す `.bin` を全部同じフォルダへ / Copy as they are: the `.cue` and every `.bin` it names, into one folder |
| CCD（`.ccd` + `.img`）/ MDS（`.mds` + `.mdf`）/ ISO（`.iso`） | **カードに直接は置けない / Not on the card as-is** | PC の `netgd send` / GUI / MCP が送る前に変換します（CCD・MDS → CDI、自己起動用の ISO → CDI か GD の cue の組）。カードリーダーで入れるときは `netgd convert` で変換してからコピーします（実機未確認、LOG R248）/ `netgd send`, the GUI and MCP convert them on the PC before sending (CCD/MDS → CDI, a self-boot ISO → CDI or a GD cue set). For a card reader, run `netgd convert` first and copy the result (not yet verified on hardware, LOG R248) |
| 通常の CD の cue / A plain CD cue | 非対応 / No | GD-ROM の cue（`REM HIGH-DENSITY AREA` あり）だけです / Only GD-ROM cues (with `REM HIGH-DENSITY AREA`) |

ISO は、ファイルの中の ISO 9660 の情報（セクタ 16 のボリュームの大きさと根のディレクトリ）から置き場所を決めます：LBA 45000 から始まるもの（GD の形の自作ソフト）は GD の cue の組に、11,702〜44,999 から始まるもの（MIL-CD の 2 つ目のセッション）は CDI にします。LBA 0 から始まる普通の ISO と、先頭のセクタに IP.BIN の無いものは断ります（推測はしません）。
An ISO is placed by its own ISO 9660 data (the volume size and root directory in sector 16): one that starts at LBA 45000 (GD-layout homebrew) becomes a GD cue set, one that starts at 11,702-44,999 (the second session of a MIL-CD) becomes a CDI. A plain ISO that starts at LBA 0, and one without an IP.BIN in its first sector, are refused (no guessing).

cue/bin の細かい条件（`MODE2/*` や `WAVE`、`POSTGAP` は断る、`.cue` は 11,760 バイトまで、など）は [`tools/netgd/README_ja.md`](../../tools/netgd/README_ja.md) の「cue/bin を送る」にあります。cue/bin の起動は実機で確認済みです（1 本）。
The fine print for cue/bin (modes such as `MODE2/*`, `WAVE` tracks and `POSTGAP` are refused; the `.cue` may be at most 11,760 bytes; ...) is in the "cue/bin" section of [`tools/netgd/README_ja.md`](../../tools/netgd/README_ja.md) (Japanese). Booting a cue/bin was verified on hardware (one title).

## 2. 電源を入れる / Powering on

Dreamcast の電源を入れると、基板は SD カードを読み、`NETGD.BIT` を FPGA に読み込み、フォルダ `01`（または `GDEMU.ini` の `reset_goto` で決めたフォルダ）を出します。GDmenu を `01` に入れてあれば、そのまま GDmenu が起動します。操作は要りません。
At power-on the board reads the SD card, loads `NETGD.BIT` into the FPGA and presents folder `01` (or the folder set by `reset_goto` in `GDEMU.ini`). With GDmenu in `01`, GDmenu simply starts; nothing needs pressing.

起動しないとき（Dreamcast が「ディスクなし」のまま）は [導入方法の §9・§10](install.md#9-初めての電源投入--first-power-on) を見てください。
If it does not start (the Dreamcast shows no disc), see §9-§10 of the [installation guide](install.md#9-初めての電源投入--first-power-on).

## 3. GDmenu でゲームを選ぶ / Choosing a game in GDmenu

GDmenu の一覧からゲームを選ぶと、NetGD がそのイメージに切り替え、Dreamcast がそれを起動します。
Pick a game in GDmenu's list; NetGD switches to that image and the Dreamcast boots it.

**フォルダの番号と GDmenu の番号は同じとは限りません。** GDmenu は「何番目か」という**位置**を NetGD に送ります。NetGD は、イメージのある番号フォルダを番号の小さい順に数えて、その位置のフォルダを出します。
**The folder number and GDmenu's number are not always the same.** GDmenu sends a **position** ("the n-th one"); NetGD counts the numbered folders that contain an image in ascending order and serves the one at that position.

- イメージの無いフォルダは数えません。後ろのフォルダが 1 つずつ前にずれます。 / Folders without an image are not counted; later folders shift up by one.
- 番号が飛んでいても詰めて数えます。 / Gaps in the numbering are closed up when counting.
- `08` と `008` のように同じ番号が 2 つあると、ディレクトリ順で先の方だけが使われます。避けてください。 / With two names for one number (`08` and `008`), only the first in directory order is used. Avoid this.
- 一覧を内蔵した GDmenu（カードを作る専用ツールで作ったもの）を使っているときは、番号を変えたあと一覧の作り直しが要ることがあります。 / If your GDmenu has the list built in (made with a card-maker tool), you may need to rebuild it after renumbering.

PC の [NetGD マネージャー（GUI）](pc-software.md) には、各フォルダが GDmenu の何番目になるかを示す「GDmenu #」の列があります。
The PC [NetGD Manager GUI](pc-software.md) has a "GDmenu #" column that shows which GDmenu position each folder gets.

## 4. 基板のボタン / The board button

基板に付いているボタンです。
The button on the board:

| 操作 / Action | 動作 / What happens |
|---|---|
| **短く押す / Short press** | 次の番号のフォルダのイメージに切り替えます。最後の次は `01` に戻り、イメージのないフォルダは飛ばします。純正と同じ形で「ディスクの入れ替え」を Dreamcast に伝え、BIOS の CD プレーヤーが新しいディスクを読み直しました。 / Switches to the next numbered folder's image (wrapping to `01`, skipping folders without an image). It tells the Dreamcast about a disc change the way the stock board does; the BIOS CD player re-read the new disc. |
| **3 秒長押し / Hold 3 s** | ドライブを止めます（以前からの動き）。再び使うには電源を入れ直します。 / Stops the drive (the original behaviour). Power-cycle to use it again. |
| **押したまま電源を入れる / Held at power-on** | ドライブを駆動しません。SWD で書き込むための逃げ道です（[導入方法](install.md)）。 / Keeps the drive off, as an escape for SWD work (see the [installation guide](install.md)). |

複数枚組のゲームの入れ替えにボタンを使えますが、**複数枚組のゲームでの確認はまだ**です。
The button can be used to swap discs of a multi-disc game, but this has **not yet been tried with a multi-disc game**.

切り替えの「窓」の長さは `GDEMU.ini` の `open_time` と `detect_time` で変えられます（§6）。
The length of the swap "window" can be changed with `open_time` and `detect_time` in `GDEMU.ini` (§6).

## 5. Dreamcast のリセット / Resetting the Dreamcast

Dreamcast をリセットすると（ハードのリセット）、基板は `GDEMU.ini` の `reset_goto` のフォルダに戻ります。普通は `reset_goto=1` にして GDmenu に戻るようにします。ゲーム中のソフトリセット（A + B + X + Y + Start など）で GDmenu に戻ることを確かめました。
When the Dreamcast is hardware-reset, the board returns to the `reset_goto` folder from `GDEMU.ini`. Normally you set `reset_goto=1` so you land in GDmenu. An in-game soft reset (A+B+X+Y+Start and similar) was verified to return to GDmenu.

注意 / Notes:

- タイトル画面などでのソフトリセットは、リセット信号を出さず、本体のメニュー（BIOS）に行くだけのことがあります。 / Some soft resets (for example on a title screen) do not pull the reset line and just go to the BIOS menu.
- 短い間にリセットが 2 回続くと、Dreamcast の側が読み込みをやめることがあります。 / Two resets in quick succession can make the Dreamcast give up reading.
- 基板に問題が起きたときの自動復帰：SD の読み誤りは読み直し、直せる種類の止まりはマイコンをリセットして同じフォルダを出し直します（約 1 秒の中断のあとゲームが続きました。電源を入れてから最大 3 回まで）。 / Automatic recovery: SD read errors are retried, and recoverable stops reset the microcontroller and present the same folder again (the game carried on after about a 1-second gap; at most 3 times per power-on).

## 6. `GDEMU.ini`

SD のルートに置く任意の設定ファイルです。**電源を入れたときに読みます。**
An optional settings file in the card root. **It is read at power-on.**

```
reset_goto=1
open_time=500
detect_time=250
```

| キー / Key | 意味 / Meaning | 範囲（既定）/ Range (default) |
|---|---|---|
| `reset_goto` | 電源投入時と、Dreamcast のリセット時に出すフォルダの番号。読み込めないときは、ビルド時に決めたフォルダ（普通は `01`）にします。 / The folder presented at power-on and after a Dreamcast reset. If it cannot be loaded, the build-time folder (normally `01`) is used. | 1〜99（0 は無効。100 以上は無視され、ビルド時のフォルダを使います）/ 1-99 (0 = off; 100 or more is ignored and the build-time folder is used) |
| `open_time` | ボタンでの切り替えの窓の前半の長さ（ms）/ First part of the disc-change window (ms) | 150〜5000、既定 500（範囲の丸めはコード・仕様による）/ 150-5000, default 500 (the clamping is per the code/spec) |
| `detect_time` | 窓の後半の長さ（ms）/ Second part of the window (ms) | 150〜5000、既定 250（同上）/ 150-5000, default 250 (same) |

- `key=value` の形で、`#` か `;` で始まる行はコメントです。 / `key=value` lines; lines starting with `#` or `;` are comments.
- **ほかのキーは使いません**（読み込んでも無視されます）。ファイルの先頭の約 4 KB だけ読むので、短く保ってください。 / **Other keys are not used** (ignored). Only roughly the first 4 KB are read, so keep it short.
- 変更したら電源を入れ直してください。 / Power-cycle after changing it.
- PC から書き換えるときは、安全のため Dreamcast 側での A ボタンの確認が要ります（[パソコンソフト](pc-software.md)）。 / Writing it from the PC needs an A-button confirmation on the Dreamcast, as a safeguard (see the [PC software guide](pc-software.md)).

## 7. CD 音声 / CD audio

CD 音声のトラックは動きます。Dreamcast の BIOS の CD プレーヤー（再生・曲送り・一時停止・停止）と KallistiOS のプログラムで確認しました。ゲーム中の音楽（曲の切り替え、繰り返し、読み込み中の再生）も、CD 音声を使うゲーム 1 本で耳で確かめました（Redump の cue/bin をそのまま置いたもの）。
CD audio tracks work. They were checked with the Dreamcast BIOS CD player (play, skip, pause, stop) and with KallistiOS programs. In-game music (track changes, looping, playing during loads) was also ear-checked with one game that uses CD audio (a Redump cue/bin copied as-is).

## 8. ファームウェアの更新（SD から）/ Firmware update from the SD card

常駐部が入っていれば（[導入方法](install.md) のおすすめの形）、SD カードのルートに新しい `NETGD.OGF` を置いて電源を入れるだけで、自動で更新されます。
With the resident installed (the recommended layout in the [installation guide](install.md)), put a new `NETGD.OGF` in the card root and power on; the board updates itself.

- 数秒で書き換えて起動します。同じファイルなら何もしません。 / It rewrites itself in a few seconds and boots; the same file does nothing.
- 壊れたファイルは書かずに断り、二度と頼みません。書き込み中に電源が切れても、次の電源投入で自動で書き直します。 / A broken file is refused and not asked for again; a power cut mid-write is repaired at the next power-on.
- BBA 経由の更新と、うまくいかないときの対処は [導入方法の §11](install.md#11-あとの更新--updating-later) にあります。 / Updates over the BBA, and what to do if it fails, are in [§11 of the installation guide](install.md#11-あとの更新--updating-later).

## 9. dcload-ip（BBA）/ dcload-ip over the BBA

ブロードバンドアダプタ（BBA）で PC とつなぐ開発用のローダー **dcload-ip** は、GDmenu から起動して使えます。PC からのプログラムの送信、実行、出力の表示を確認しました。dcload-ip 自体は各自で用意します（このプロジェクトには含まれません）。
**dcload-ip**, the development loader that talks to a PC through the Broadband Adapter (BBA), can be started from GDmenu. Uploading, running and showing output from the PC were verified. You supply dcload-ip yourself; it is not part of this project.

PC と Dreamcast を LAN ケーブルで直結する場合の既定は、PC が `192.168.10.1`、Dreamcast が `192.168.10.2`（サブネットマスク 255.255.255.0）です。PC ソフトはこの Dreamcast のアドレスを既定にしています。
For a direct cable the defaults are the PC at `192.168.10.1` and the Dreamcast at `192.168.10.2` (netmask 255.255.255.0). The PC software uses that Dreamcast address by default.

PC では DreamSDK の `dc-tool-ip` を使います。例 / On the PC you use DreamSDK's `dc-tool-ip`, for example:

```
dc-tool-ip -t 192.168.10.2 -x program.elf
```

**`dc-tool-ip` を強制終了しないでください**（Dreamcast の電源の入れ直しが必要になります）。
**Do not kill `dc-tool-ip`** (the Dreamcast then needs a power cycle).

dcload-ip を土台に、PC から SD カードを管理するプログラム（netgd-mgr）を Dreamcast で動かせます。[パソコンソフト](pc-software.md) を見てください。
With dcload-ip as the base, you can run the SD-card manager program (netgd-mgr) on the Dreamcast; see the [PC software guide](pc-software.md).

## 10. netgd-menu（NetGD 専用メニュー）/ netgd-menu (NetGD's own menu)

`tools/netgd-menu` は、NetGD のファームウェアにだけ対応した Dreamcast 用のメニューです（フォルダ `01` に GDmenu の代わりに置きます）。自分でビルドします。
`tools/netgd-menu` is a Dreamcast menu that only works with the NetGD firmware (placed in folder `01` instead of GDmenu). You build it yourself.

> [!NOTE]
> **実験的です。普段使うのは GDmenu をおすすめします。** 一覧の表示は実機で動きました。しかし 2026-12-06 の実機試験では、dcload-ip から起動した netgd-menu でゲームを選ぶと、選んだゲームではなく GDmenu が起動しました（直し方は入れてありますが、実機では未確認です）。BBA から SD にゲームを取り込む機能も実機未確認です。
> **Experimental; use GDmenu for everyday play.** The list works on hardware. In the 2026-12-06 hardware session, however, choosing a game in netgd-menu started from dcload-ip launched GDmenu instead of the chosen game (a fix is in, but not yet verified on hardware). Importing games over the BBA from the menu has not been verified on hardware either.

詳しい使い方とボタンの割り当ては [`tools/netgd-menu/README_ja.md`](../../tools/netgd-menu/README_ja.md)（日本語）にあります。
Usage and button assignments are in [`tools/netgd-menu/README_ja.md`](../../tools/netgd-menu/README_ja.md) (Japanese).

## 11. 既知の制限 / Known limits

- **読み込みの速さ**は純正とほぼ同じです（大きな読みの平均で、現在の既定の読み方は約 2,200 KiB/s、純正は約 2,279 KiB/s で約 97 %。測り方は同じではありません）。 / **Read speed** is about the same as stock (large reads average about 2,200 KiB/s with the current default read path; stock is about 2,279 KiB/s, so about 97 %, measured under different conditions).
- MDS / CCD は非対応です。 / MDS / CCD images are not supported.
- 複数枚組のゲームでのディスクの入れ替えは未確認です。 / Disc swapping in a multi-disc game is untried.
- 遊んでいる最中にカードを差し替えること（活線挿抜）は対象外です。 / Swapping the card while running is not supported.
- 電源投入のたびに起動する場所は 1 つ（`01` または `reset_goto`）で、選べるのは GDmenu などのメニュー経由です。 / One folder is booted at power-on (`01` or `reset_goto`); you choose games through a menu such as GDmenu.
- 純正の GDEMU の機能のうち、まだ入っていないものがあります。差の一覧は [`docs/research/gdemu6-and-parity.md`](../research/gdemu6-and-parity.md)（日本語）にあります。 / Some stock GDEMU features are not in yet; the gap list is in [`docs/research/gdemu6-and-parity.md`](../research/gdemu6-and-parity.md) (Japanese).
- 基板は Dreamcast から給電します。SWD で作業するときは [導入方法](install.md) の電源の注意を守ってください。 / The board is powered by the Dreamcast; follow the power notes in the [installation guide](install.md) when working over SWD.

動作の最新の確認状況は [README の「状況」](../../README.md#状況--status) にあります。
The latest verification status is in the "Status" section of the [README](../../README.md#状況--status).
