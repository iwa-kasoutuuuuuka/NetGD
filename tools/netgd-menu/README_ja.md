# netgd-menu（NetGD 専用メニュー）

Dreamcast 用のメニュー。NetGD のファームにだけ対応する。設計は `docs/design/menu-app.md`。
もとはフォルダ `01` に置くゲームの一覧として作った。今は **DC TOOLBOX ディスク**（下の「Tools メニュー」）として、GDmenu（フォルダ `01`、変更しない）から別のフォルダで起動する使い方も持つ（フェーズ 1、2026-12-10）。

> **実機で確かめたこと・まだのこと（LOG R243・R245・R251・R256・R258・R261・R264）**
> - 実機で動いた：**dcload-ip から起動した** netgd-menu（R240 のビルド）。一覧、CRAZY TAXI（フォルダ 16）と cue/bin のフォルダ 179 の起動（`52 82` → BIOS への引き渡し → ゲームのタイトル画面、R245 M1・M2）、情報画面での引き渡し方の切り替え（R243）、起動したゲームの中のリセットで GDmenu に戻ること（R245 M3、ファームは R242 の rstgrace）。
> - DC TOOLBOX ディスク（`make toolsdisc`）：GDmenu から起動し、Tools メニューから SD / VMU Manager と dcload-ip が起動する（R251）。Manager から Y でこのメニューに戻る（R256・R258・R261）。R263 の版も起動して Tools メニューが出る（R264。「SD card (differs)」の表示は未確認）。
> - まだ：**`make cdi` の netgd-menu.cdi からの起動**、BBA からの取り込み（Y）、箱絵、**SD の `/NETGD/TOOLS` 版の tool の起動**、PAL・VGA、純正 GDEMU、そのほか下の「初回確認リスト」の多く。
> - ビルド：この PC の DreamSDK（R4、KOS 2.3、gcc 13.2.0）でビルドできる（2026-12-10、警告なし）。CI（`.github/workflows/kos.yaml`）でもコンパイルする。ホストの試験は下の「テスト」。
> 純正 GDEMU には対応しない。起動時にまず `52 00`（GDEMU_VERSION、純正の記録と同じ CDB）だけを送り、**NetGD の 5.20.0 と答えたときだけ** `E0 03`（VERSION）を送る（netgd-t2 と同じ `fw_probe_netgd`）。それ以外（純正の 5.20.5 など）には `E0` を 1 個も送らず、SD にも触らず、理由（例「GDEMU 5.20.5 is not NetGD: no NetGD command sent.」）を出して START で BIOS に戻るだけ。

## 何をするか

1. SD カードのルートを **メニュー自身が読み**（セカンダリ IDE ディスク + FatFs、読み取り専用）、番号フォルダ（`02`、`03`、…）と名前フォルダ（`netgd-send --name` で書いたもの）を一覧にする。フォルダ `01`（このメニュー）は出さない。
2. 十字キーで選び、**A** で起動。`0x52`（番号指定）または `E0 05`/`E0 02`（名前指定）でファームにマウントさせ、READY を待ってから BIOS に戻る。BIOS の画面で「プレイ」を選ぶ（既定）。情報画面（X → Information）で「本体を再起動する」方式に切り替えられる。
3. タイトルは先に見つかったもの：`GAME.CFG` の `title`、`NAME.TXT` の 1 行目、GDI の高密度トラックの IP.BIN、フォルダ名。ASCII 以外は `?`。

| ボタン | 一覧 | 取り込み（手順 6 以降） |
|--------|------|-------------------------|
| 上下（アナログも） | 1 件移動（押し続けで連続） | — |
| 左右、L/R | 1 ページ（15 件） | — |
| A | 起動 | 確認画面で許可（1 秒押し続け） |
| X | Tools メニュー（情報画面・SD / VMU Manager・dcload-ip・戻る） | — |
| Y | 取り込み画面へ | — |
| START | BIOS メニューへ（確認あり） | — |

## ビルド

DreamSDK のシェル（`KOS_BASE` 設定済み、KOS は 2.3.0 のユーザーフォーク）：

```
cd tools/netgd-menu
make                 # netgd-menu.elf（KOS の TCP のまま：NGTP の窓 16 KiB × 1）
make tcpfix          # netgd-menu-tcpfix.elf（直した net_tcp.c を一緒にリンク：当面 16 KiB × 1）
make cdi             # netgd-menu.cdi（SD のフォルダ 01 用。CI では作らない）
```

PowerShell からは `.\build.ps1 [-Debug] [-TcpFix] [-Cdi] [-Make 'NM_IP=0x...'] -BbaTools <Dreamcast-Dev-Tools-for-BBA のフォルダ>`。

- **B ボタン**：B は「離された」のを見てから数える（`../netgd-recv/src/ng_btnguard.h`。実機で B が押されっぱなしに見えるパッドがあった）。B が固まっている間は、情報画面・BIOS 確認・取り込み画面（待機中）・Drive not ready のダイアログは START で戻れ、画面にそう出る。転送中は PC 側から止める。A と START も離されたのを見てから数える。保護フォルダの強制の確認は、質問が出てから A をいったん離し、1 秒長押しすると許可になる（固まった A や全ボタン押下に見える状態では許可されない）。それ以外の正常なパッドの操作は変わらない。
- オブジェクトは `build/kos/`（tcpfix は `build/kos-fix/`）に出る（`tools/netgd-recv/src/*.c` と FatFs のオブジェクトもここ。netgd-recv 側のビルドには触らない）。
- **NGTP の窓**（WANT の大きさ × 同時数）：既定は **16 KiB × 1**。KOS 2.3 の TCP は窓より大きいフレームでほぼ止まる（R178：32〜64 KiB で 4〜6 KB/s）ため。`make tcpfix` も当面 **16 KiB × 1**（64 KiB × 2 は g2netbench p4 と同じ形で実機の Dreamcast が 2 回止まった。原因は未解明で、この既定は止まる形を避けるだけ。`make tcpfix NM_WANT=65536 NM_DEPTH=2` で明示できる（素の TCP のビルドでは無視）。`tools/netgd-t2` と同じ仕組み：`$(KOS_BASE)/kernel/net/net_tcp.c` を写して `../kos-patches/net_tcp-rx-fix.patch` を当て、ここでコンパイルしてリンク。リンクマップで直した版が入り KOS の `net_tcp.o` が入っていないことを確かめる。DreamSDK は変更しない）。受信バッファ（= TCP の窓）は両方とも listen の前に 20480 B（`make NM_RCVBUF=…` で変更）。取り込み画面の 4 行目に `window 16 KiB x 1 (stock tcp)` のように出る。
- `make NM_IP=0xC0A80A02`：固定 IP（既定 192.168.10.2）。数値だけ（引用符つきの `-D` は kos-cc を通らない）。
- `make cdi` が使うツール（`sh-elf-objcopy`、`scramble`、`makeip`、`mkisofs`、`cdi4dc`）は変数で差し替えられる（`MKISOFS=... make cdi`）。**`mkisofs`・`cdi4dc` が DreamSDK に入っているかは未確認**（無ければ `mkdcdisc` に替える）。`ip.txt` の書式も実機の DreamSDK の `makeip` で確かめること。
- `make NM_HANDOFF_DEFAULT=1`：既定の渡し方を再起動にする（0 = BIOS メニュー）。`make NM_SHOW_SLOT1=1`：フォルダ `01` も一覧に出す。
- `make NM_HANDOFF_TUR=1`：BIOS に渡す前に TEST UNIT READY を 20 ms ごとに送って待つ（2 回続けて READY で渡す。実機試験 H2 の変種 B）。**既定（0）は送らず、`52 82` が成功した時点で BIOS に渡す**（変種 A）。ファームは UNIT ATTENTION を BIOS に残す設計なので、メニューの TUR がそれを消費すると、BIOS が古い目次のままになるおそれがある（R104 の指摘 3、推測）。

- Tools メニューの組み込み版：`make NM_TOOL_NGMGR=<netgd-mgr.bin> NM_TOOL_DCLOAD=<dcload-ip の loader.bin>`（どちらも省ける。省いた tool は SD の `/NETGD/TOOLS/` にあるときだけ起動できる）。`make tools-bins`・`make toolsdisc` は下の「Tools メニュー」。

開発中の実行：`dc-tool-ip -t <IP> -x netgd-menu.elf`（一覧と起動だけ。dcload-ip が BBA を使っているので、取り込みは無効：Y を押すと「Started from dcload: use netgd-recv」と出る）。

## SD カードへの置き方

DC TOOLBOX ディスクとして使うとき（GDmenu を `01` に残す）は、下の「Tools メニュー」の「SD への置き方」。

メニューをフォルダ `01` に置くときは、`01` に `netgd-menu.cdi` を入れる（他の `.gdi`／`.cdi` は置かない）。ゲームは `02`、`03`、…（2〜4 桁の数字）に置く。`GDEMU.INI` の `reset_goto=1` は、再起動方式を使うかどうか（H3）が分かるまで、渡し方を BIOS（既定）にしたときだけにする。

## Tools メニューと DC TOOLBOX ディスク（フェーズ 1、2026-12-10）

目的：SD のフォルダ `02`（dcload-ip の CDI）と `03`（netgd-mgr の CDI）を、1 枚の「DC TOOLBOX」ディスクにまとめる（名前は NetGD のファームと紛れないように、ユーザーが決めた。IP.BIN の題名・`name.txt`・画面の 1 行目の `DC TOOLBOX` は `src/nm.h` の `NM_TOOLBOX_TITLE` の 1 か所で決め、Makefile もそこから読む。netgd-mgr の目印の判定 `MGR_SELF_TITLE_TOOLS` は同じ文字列を別に持つ）。フォルダの番号は決めていない（空いているどのフォルダでもよい）。GDmenu（`01`、クローズドソース）は変えない。DC TOOLBOX ディスクはこのメニューそのもの（ゲームの一覧としても使える）に、tool を 2 つ組み込んだもの。実機での確かめ方は `docs/research/hw-tools-disc.md`。

### 画面と操作

一覧（または「NetGD firmware not found」「SD card ...」の画面）で **X** → Tools メニュー：

| 行 | A | 右側の表示 |
|----|---|-----------|
| Information | 今までの情報画面（X で出ていたもの。A で引き渡し方の切り替え、B で Tools メニューへ） | `firmware, card, hand-off` |
| SD / VMU Manager | netgd-mgr を起動 | `SD card   524788 bytes`／`SD card (differs) 542612 bytes`／`built-in  …`／`not available`／`needs the NetGD firmware` |
| dcload-ip | dcload-ip を起動 | 同上 |
| Back | 元の画面へ（B と同じ） | |

- 上下で選ぶ。B（B が固まっているときは START）で元の画面へ。tool の行では下に、カードの `/NETGD/TOOLS/<名前>.BIN` の状態・組み込み版の大きさ・A で何が起動するかが出る。
- `SD card (differs)`：カードのファイルが起動に使われ、その大きさが組み込み版と違う（古い `/NETGD/TOOLS` のファイルが新しい組み込み版より黙って優先されるのを見えるように。R262 N1）。大きさ（`f_stat`）だけを比べ、ファイルは読まない（同じ大きさで中身が違うものは見分けない）。下の行も `A starts the SD card's copy (differs in size).`。
- **Y**（tool の行）：カードに使えるファイルがあっても**組み込み版**を起動する（カードのファイルが壊れていても tool を使えるように）。
- 起動：A →「Loading … from the SD card …」→（カードから読むときは RAM に読み込む）→「Starting SD / VMU Manager …」と、出どころ・大きさ・CRC-32 を 0.7 秒出す → 起動。tool からメニューへ直接は戻らない（arch_exec はメニューを消す）。**SD / VMU Manager からは Y を 1 秒押し続けるとこのメニューに戻れる**（2026-12-11、`feat/mgr-back`。実機ではフォルダ 02 の DC TOOLBOX → Manager → Y でこの一覧が出た（LOG R256、T6a）。PC が読んだ後に戻る・書いた後の拒否（T6b・c、R258）と dcload の下の拒否（T6d、R261）も確認）：Manager がカードで `NETGD-MGR.TAG` のある `DC TOOLBOX` のフォルダ（ちょうど 1 つ）を探し、SD セッションを終えてから `52 82 n` でそのフォルダをマウントし直して再起動する。rstgrace（R242）のファームで BIOS がこのディスクを起動し、メニューが最初から出る。SD に何か書いた後・許可の質問中・ジョブ中・dcload の下・NetGD と分からないとき（純正 GDEMU）では断る（書いた後は今までどおりリセット → GDmenu → DC TOOLBOX）。詳しくは `tools/netgd-mgr/README_ja.md` の「DC Toolbox のメニューに戻る」。dcload-ip からは戻らない（本体をリセット → GDmenu）。メニューは変えていない（Manager がカードで決めるので、メニューからの引き渡しは要らない）。
- 読めなかった・メモリが足りないときは、何も手放さずに Tools メニューに戻り、ステータス行に理由（組み込み版があれば `(Y: built-in)`）。

### tool の出どころ（この順）

1. SD カードの **`/NETGD/TOOLS/NGMGR.BIN`**（netgd-mgr）・**`/NETGD/TOOLS/DCLOAD.BIN`**（dcload-ip）。8.3 の名前。メニューの軽いマウント（FatFs、読むだけ）で読む。**使えるのは 1,024〜4,194,304 バイトで、ELF でない（先頭が `7F 45 4C 46` でない）ファイル**。それ以外は理由を出して無視し、次へ（`too small`・`too large`・`an ELF file`・`read error`）。
2. メニューに**組み込んだ版**（ビルドのとき `NM_TOOL_NGMGR=`・`NM_TOOL_DCLOAD=` で与えたファイル、`.incbin`）。
3. どちらも無ければ `not available`（A を押しても何もしない）。

ファイルは**スクランブルしていない**バイナリ（ELF を `sh-elf-objcopy -R .stack -O binary` したもの。dcload-ip は `target-src/1st_read/loader.bin`）。CD の `1ST_READ.BIN`（スクランブル済み）は見分けられず、起動すると落ちる（そのときはリセット → Y で組み込み版）。フォルダ `NETGD` はゲームの一覧に出さない。

### 起動の前に手放すもの（`nm_ui.c` の `tools_teardown`、この順。ホスト試験で順番と結果を確かめる）

1. 箱絵の読みかけのファイルを閉じる。2. FatFs の軽いマウントを外す。3. SD セッションを DISARM（b4。ファームはディスクを出す状態に戻る）。4. ネットワーク：`nm_net_shutdown`（クライアント・UDP・リッスン・dc-tool-ip のコンソールのソケットを閉じ、スタックが上がっていれば KOS の `net_shutdown`：BBA の受信スレッドを止め、受信を止め、割り込みを外す。`net_init` のスレッドがまだ待っているときは呼ばない）。
5. そのあと `nm_plat_exec` → KOS の `arch_exec`（`src/tools_kos.c`）：割り込みを止め、`arch_shutdown`（maple・PVR・映像・音・ASIC・タイマー。`INIT_NET` を付けていないのでネットワークには触らない → 上の 4 で済ませる）、ブートローダーの SR・VBR を戻し、スタック上のトランポリンがキャッシュを切ってイメージを **0x8C010000** に前から順に写して飛ぶ。写し先がトランポリン（main のスタック、RAM の上端）に届く大きさや、写し元と重なって壊れる場所は `tools_kos.c` が断る（そのときは一覧を読み直して Tools メニューに戻る）。

### NetGD でないとき・SD が読めないとき

- 純正 GDEMU など（「NetGD firmware not found」）：X → Tools。**dcload-ip だけ**（組み込み版）。SD / VMU Manager は E0 コマンドを送るので出さない（`needs the NetGD firmware`）。カードにも触らず、`52 00` 以外は何も送らない（ホスト試験）。
- 「SD card ...」の画面：組み込み版の tool は起動できる（カードは読まない）。

### 子のプログラム（コードを読んで確かめたこと、LOG にはまだ書いていない）

- **netgd-mgr**：新しい KOS として 0x8C010000 から起動する（.bss も消える）。BBA は `bba_init` → `gaps_detect`（GAPS をいったん切る）→ `gaps_init` → `rtl_reset` で一から設定し直すので、メニューが BBA を使ったあとでも、dcload-ip が BBA を使ったあとに `dc-tool-ip -x` で起動するいつもの形（実機で使っている）と同じ。KOS 2.3 の「2 回目の `net_init` で落ちる」（`nm_netup.h`）は 1 つのプログラムの中の話で、子の `net_init` は子にとって 1 回目。
- **netgd-mgr の守り（G5）**：GDmenu → DC TOOLBOX → SD / VMU Manager と起動すると `dcload_type` は NONE → **standalone**。standalone の netgd-mgr は `NETGD-MGR.TAG` のあるフォルダを自分のフォルダとして守る。**目印が無いと** GDEMU.INI の `reset_goto`（ふつう 01）か GDEMU.CFG の `image=` のフォルダを守るだけで、DC TOOLBOX のフォルダは PC から消せてしまう。そこで：
  - `make toolsdisc` の SD フォルダ（`build/sd/dc-toolbox/`）は `NETGD-MGR.TAG` を持つ（カードリーダーで入れる）。
  - BBA で入れるときは `py -3 -m netgd install-mgr <…>\DC-Toolbox.cdi --slot N`（netgd-mgr を **IP.BIN の題名 `DC TOOLBOX`** のディスクにも目印を付けられるようにした：`tools/netgd-mgr/src/mgr_sd.c`、ホスト試験 `test_3_selftag_tools_disc`）。目印のあるフォルダは standalone の netgd-mgr からは変えられない（DC TOOLBOX ディスクの入れ替えは dcload の下の netgd-mgr か `install-mgr --untag`）。
  - `/NETGD/TOOLS/` は守らない（PC から `put` で tool を入れ替えられるように）。壊れたファイルを入れたら Y。
- **dcload-ip**：ローダーから普通に起動する（0x8C004000〜0x8C00FFFF を消し、dcload と例外ハンドラを写して main へ）。`adapter_detect` → `bb_init` が GAPS を設定し直し（初期化済みの印のビットがもう立っているので待たない）、RTL8139 をソフトリセット 2 回で設定し直す。受信バッファは GAPS 側の 0x01840000（主記憶ではない）なので、止め損ねた RTL8139 があっても主記憶は壊さない。メニューがネットワークを使ったときは KOS の `net_shutdown` が受信を止めている。映像も dcload が自分で設定する（`disp_info`）。
- **実機で確認済み**（LOG R251・R261）：arch_exec の後に netgd-mgr が起動して PC から ping・ARM・一覧が通る、dcload-ip が起動して `dc_auto` の送信・実行・コンソール・`/pc/` の読みが通る、DC TOOLBOX のフォルダが `NETGD-MGR.TAG` で保護される、netgd-mgr が単体起動として「戻る」を出す。
- **実機でしか分からないこと**（上の項目のほかに、次の問いの残り）：arch_exec の後に netgd-mgr・dcload-ip の画面が正しく出るか（KOS の `vid_shutdown` の後）、dcload-ip が ping に答え `dc-tool-ip -x` を受け取るか（KOS の後の BBA。dcload 自体は `02` と同じバイト列なので、違いは「BIOS からでなく KOS の arch_exec から起動する」ことだけ）、netgd-mgr が BBA を上げ HTTP に答えるか、netgd-mgr が `(standalone)` と出るか（同じ電源投入の中で先に dcload-ip を動かしたとき、0x8C004004 の dcload の印が残っていて `(dcload)` と出ないか）、`NETGD-MGR.TAG` で DC TOOLBOX のフォルダが守られるか、GDmenu の In-Game Reset のフック（R243）がそのまま働くか、カードから 0.5 MB を読む時間。

### dcload-ip の出どころ（組み込み版、2026-12-10 のビルド）

**今 SD のフォルダ `02` から使っている dcload-ip と同じもの**を組み込む（ユーザーの指示、2026-12-10）。

- ソース：DreamSDK に入っている **dcload-ip 2.0.3**、`C:\DreamSDK\opt\toolchains\dc\dcload\dcload-ip`、commit **`a78576cde53220887f38bba68143265b2c66f5a5`**（2025-12-12、"Update version from 2.0.2 to 2.0.3 in README"）。その木の未コミットの変更は `Makefile.cfg` だけで、DreamSDK Manager が当てたもの（先頭と末尾の注記、`STANDALONE_BINARY = 1`：PC の dc-tool を静的リンクにする設定で、Dreamcast 側のビルドには関係しない）。
- 作り方：dc-bba-tools の `scripts\make_dcload_disc.ps1 -Ip 192.168.10.2`（`02` の CDI を作ったもの）と同じ。木を丸ごとではなく `Makefile.cfg`・`Makefile.hostdetect`・`COPYING`・`README.md`・`target-src`・`target-inc` を `build/dcload-ip/` に写し、写しの `DREAMCAST_IP` の行だけを `192.168.10.2` に書き換え、`make -C target-src distclean` と残ったビルドの出力（`*.o`・`*.bin`・`*.elf` など。DreamSDK の木には別の IP でビルドした物が入っている）を消してから `make -C target-src`。**元の木（DreamSDK）と dc-bba-tools は変えない。** ほかの設定は `Makefile.cfg` のまま（`USING_KOS_GCC = 1`、`-Os -ml -m4-single-only`、BBA の受信 FIFO の待ち 10 / 1800 µs など）。コンパイラは DreamSDK の sh-elf-gcc 13.2.0。警告なし。
- 結果：`build/tools/DCLOAD.BIN` = `target-src/1st_read/loader.bin`（スクランブル前）23,904 B、sha256 `3e6313f4c768fb0fe9195862a3eed457702f4ba31fc0f3a5fd4c0af3405c443c`。**dc-bba-tools の `build\dcload-ip\target-src\1st_read\loader.bin`（2026-11-03）とバイト単位で同じ**。その `1st_read.bin`（スクランブル後）は `out\dcload-ip.cdi` と `out\dcload-ip_gdemu.cdi`（= `gdemu_sd_cdpark\44\disc.cdi`、`DCLOAD-IP BBA 192.168.10.2`）の中にそのまま入っている（2,048 B ごとに照合）。`tools_bins.sh` はビルドの後、IP の文字列が `DCLOAD.BIN` の中にあることを確かめる。`build/tools/BUILDINFO.txt` に同じことを書く。
- IP が効くこと（2.0.3 のソースで確かめた）：`target-src/dcload/Makefile` が `-DDREAMCAST_IP=\"192.168.10.2\"` を渡し、`dcload.c` の `set_ip_from_file()` が起動のたびにこの文字列を 10 進で読む（`192.168.10.2` も `192.168.010.002` も同じ。0.x.x.x なら DHCP）。読むのは `our_ip` の下位バイトが 0 のときだけ（例外から戻ったときに前の値を保つため）だが、ローダーが 0x8C004000〜0x8C00FFFF を 0 で埋めてから dcload を写すので、新しい起動では必ず読む。
- arch_exec で起動してよいこと（2.0.3 のソースで確かめた）：ローダーは `-Ttext=0x8c010000` でリンクされ、BIOS から受け取るレジスタやメモリの状態を何も使わない（SR を `0x500000F0` にし、キャッシュを切り、上の領域を消し、例外ハンドラを 0xAC00F400・dcload を 0xAC004000 に写して飛ぶ）。dcload の `start`（`dcload-crt0.s`）も SR・キャッシュ・自分のスタック・.bss を自分で設定する。KOS の `arch_exec` が 0xAC010000 に写して飛ぶのは、BIOS が 1ST_READ.BIN を置いて飛ぶのと同じ番地。BIOS の領域（0x8C000000〜0x8C003FFF、GD-ROM のシステムコール）は KOS もメニューも書かないので、GDmenu から `02` を起動したときと同じものが残る。
- ライセンス：**GPL-2.0-or-later**（`COPYING` は GPL 版 2、ソースの見出しは "either version 2 ... or any later version"）。DC TOOLBOX の CDI を人に渡すときは、dcload-ip のソース（上の commit と `Makefile.cfg`）と `COPYING`（`build/tools/DCLOAD-COPYING.txt`）を一緒に渡すこと。
- 別の dcload-ip にしたいとき：`make tools-bins DCLOAD_SRC=<木> DCLOAD_IP=<IP>`。別の版の木（1.0.5、`f72d699`）は前の版のこのブランチ（`e6cf06fe`）で組み込んでいたが、`02` と違うのでやめた。1.0.5 は IP を各オクテット 3 桁で書く必要がある（`192.168.010.002`）。

### ビルド（DreamSDK のシェル）

```
cd tools/netgd-menu
make tools-bins      # build/tools/NGMGR.BIN（tools/netgd-mgr を make して objcopy）と DCLOAD.BIN（上の dcload-ip 2.0.3）、BUILDINFO.txt
make toolsdisc       # netgd-tools.elf（build/tools/*.BIN を組み込み）→ DC-Toolbox.cdi（mkdcdisc -N、題名 DC TOOLBOX）と
                     # build/sd/dc-toolbox/（DC-Toolbox.cdi・name.txt「DC TOOLBOX」・NETGD-MGR.TAG）
make toolsdisc NM_TOOL_NGMGR=<…> NM_TOOL_DCLOAD=<…>    # 別のファイルを組み込む（片方だけでもよい）
make toolsdisc TOOLS_CDI_VIA=ipbin TOOLS_CDI=DC-Toolbox-ipbin.cdi   # CDI を make cdi の道（makeip・scramble・mkisofs・cdi4dc）で作る
```

- `TOOLS=1` のオブジェクトは `build/kos-tools/`（`make`・`make tcpfix` とは別）。組み込みのファイルは `tools_embed.sh` が検査して（大きさ 1,024〜4,194,304、ELF でない）`tools_embed.S` を作る（中身が変わったときだけ書き直す）。入力が無ければ大きさ 0 の印だけで、その tool は組み込み無し。**`.bin`・`.cdi`・`IP.BIN` はコミットしない**（`build/` と `*.cdi` は `.gitignore` 済み）。
- 2026-12-10 のビルド：`netgd-tools.elf` 3,806,448 B（text 991,560）、`DC-Toolbox.cdi` 4,131,017 B（sha256 `42c39effd0cd535cb9bf66c6fe6bdc2e3b4dded9eeea1d67e7263c436996ad80`）、組み込み `NGMGR.BIN` 524,788 B・`DCLOAD.BIN` 23,904 B（dcload-ip 2.0.3）。`make cdi`（`netgd-menu.cdi`、2,351,048 B）も通る（`ip.txt` の `Version` を makeip が受け付ける `V0.100` に直した）。
- **mkdcdisc を既定にした理由**：netgd-mgr の CDI（`tools/netgd-mgr` の `make cdi`）と同じ道具・同じ `-N` で、その CDI は GDmenu → NetGD のファームで実機で起動している（R219 など）。`make cdi` の道（音声 + データの 2 セッション、`-C 0,11702`）の CDI は NetGD で起動を確かめたものが無い。

### SD への置き方

1. `build/sd/dc-toolbox/` を**フォルダごと**カードの空いている番号のフォルダ（例 `07`）に写す（中身：`DC-Toolbox.cdi`・`name.txt`・`NETGD-MGR.TAG`）。BBA なら `py -3 -m netgd install-mgr <…>\tools\netgd-menu\DC-Toolbox.cdi --slot 4`（Dreamcast で A）。
2. （任意）カードの `/NETGD/TOOLS/` に `NGMGR.BIN`・`DCLOAD.BIN`（`build/tools/`）。無くてもよい（組み込み版が使われる）。
3. 実機で自分の手元の組み合わせを確かめるまでは、今の `02`（dcload-ip）と `03`（netgd-mgr）は**消さない**。入れ替えは実機の確認の後（そのとき GDmenu の番号が動くことに注意）。

### 制限（フェーズ 1）

- メニューは自分がどのフォルダから起動したかを知らない（b4 にそれを答えるコマンドが無い）。DC TOOLBOX のフォルダは一覧に「DC TOOLBOX」として出る（選ぶと `52 82` で自分をもう一度起動するだけ）。メニュー自身の取り込み（Y、NGTP）はこのフォルダを守らない（守るのは既定のイメージと `01` だけ）。
- tool からメニューに戻る道は無い（リセット）。`TOOLS=1` と `TCPFIX=1` の組み合わせは作っていない。

## スタックの最高水位を読む（ファームの機能 `stack-hw`、実機未検証）

`docs/PLAN.md` A-1 の実測用。ファームを cargo の機能 `stack-hw` 付きでビルドしたときだけ使える（既定のビルドには入らない。入れないときのイメージは従来と同じバイト列）。

- ファーム：`main` がクロックの初期化の直後に、空いているスタック（`__sheap` から、そのときの SP の 32 バイト下まで）を `0xC5C5C5C5` で塗る。
  `0xE0` のサブコマンド 9（STACK、読むだけ）が、下から見て最初に塗りが消えた語を探し、20 バイトの応答を返す：
  `"NGSK"`、形式 1、予約 3 バイト、`reserved`（スタック領域の大きさ）、`used`（リセット以降の最高水位）、`unpainted`（塗らなかった上端。`used` はこれより小さくならない）。すべて u32 リトルエンディアン、バイト数。
  VERSION の機能バイトの bit 3（`0x08`）が「STACK に答える」の印。形式の定義は `common/stackmark/src/lib.rs`。
- メニュー：情報画面（**X** → Information）に入るたびに 1 回だけ読み、`Stack         4816 of 7128 bytes used` の行（9 行目）を出す。`used` が `reserved` に届いていれば末尾に `OVERRUN`（スタックが静的変数の領域まで来た）。bit 3 の無いファームには送らず、行も出ない。

実機での手順：

1. ファームをビルドして書き込む（2E の常駐部レイアウトの例）：
   `DEFMT_LOG=off cargo build --profile release-z --features sam3u2e,resident,sd-fast,stack-hw`（4E は `cargo build --release --features stack-hw`）。封印・書き込みはいつもどおり。
2. 電源を入れ、測りたい操作をする（ゲームの起動、ディスクの切り替え、CDDA、GDI の多いフォルダなど）。値は **MCU のリセット（電源投入）からの最大**で、電源を切ると消える。
3. 電源を切らずにメニュー（フォルダ `01`）へ戻る（`reset_goto=1` で本体のリセット、など）。**本体のリセットボタンで MCU までリセットされるかは未確認**：戻った直後に値が小さければ、リセットされている。
4. 一覧で **X** → Information（A）。情報画面の `Stack` の行を読む。機能の欄が `features 0x0F` なら `stack-hw` のファーム。
5. BBA があれば `netgd-recv` でも読める：書き込みセッションの開始時、`NGD:HELLO` の次の行に `NGD:STACK fmt=1 reserved=… used=… free=… unpainted=…` が出る（`dc_auto` のログと `result.ngr`）。
6. defmt のログを有効にしたビルド（4E、プローブ）では、STACK を読むたびに `stack high-water … of … bytes` がログに出る。

読み方の注意：塗りの方式なので、書き込まずに確保しただけのスタック（埋めなかったバッファ）は数えない（実際より小さく出ることがある）。静的見積もり（LOG R127・R131）の最深経路 5,200 B（release）／4,800 B（release-z resident）と比べる。

## テスト（この PC でできるもの）

```
py -3 tools/netgd-menu/test/run_tests.py             # ホストでのメニュー中核の試験（要 gcc、144 件（2026-12-10）。取り込みは 127.0.0.1 のソケット）
py -3 tools/netgd-recv/test/run_tests.py             # 受信コアの試験（既存 + 軽いマウントとメニュー用コマンド）
```

`menu_host`（`test/menu_host.c`）はメニューの中核を仮想時計で動かす。`menu_host ui <img> <sectors> --script "scan D A t:2000 dump"` のように、ボタンの列を与えて画面とファームへのパケットを見られる。カードのイメージは `tools/netgd-recv` の `test_host mkimage`／`addfile`／`mkdirs` で作る（`run_tests.py` が両方をビルドする）。

実装したもの：一覧・走査・タイトル・起動（0x52／名前）・READY 待ち・情報画面・BIOS への渡し、BBA からの取り込み（NGTP 版 1）。**実機では一覧・番号の起動・BIOS への渡し・情報画面での切り替えを確認（R243・R245）。BBA からの取り込みは未確認。** UDP の探索（設計の手順 9）、箱絵（設計の手順 11）。無いもの：ファーム更新の統合、実機の数字で決めるもの（設計の手順 10・12、任意）。

## BBA からの取り込み（実機未検証）

1. 一覧で **Y**。メニューが BBA を**手で**起こし（DHCP なし。下の「BBA の立ち上げ」）、IP アドレス・ポート 20039・4 桁の合言葉を出して待つ。この間は SD カードの読み取り専用マウントを外している（書き込みセッションと同時には持たない）。
2. PC：`python tools/netgd-send/netgd-send.py push game.gdi --host <IP> --code <合言葉> --slot auto`（詳しくは `tools/netgd-send/README_ja.md`）。最初の要求でファームの書き込みセッションが開く（メニューのイメージは排出される。メニューは RAM 上で動き続ける）。
3. 進捗は本体の画面と PC の両方に出る（同じ `NGD:` 行）。**B**：待機中は取り込み画面を出る、転送中は安全に止める（PC は終了コード 2。同じ `push` で続きから再開）。保護フォルダ（`GDEMU.CFG` の既定・`01`）への上書きは、PC の `--force` と本体で **A を 1 秒押し続ける** の両方が要る（B か 30 秒で拒否）。
4. PC が `FINISH` を送る、B で出る、または要求が 5 分来ないとセッションを閉じ（既定のイメージが戻る）、一覧を読み直す。新しいゲームが出る。閉じられなかったときは「Could not close the session: reset the console」と出て止まる（リセットでファームが戻す）。

構成：`src/ngtp.h`・`ngtp_frame.c`（フレーム）、`ngtp_srv.c`（サーバ。受信コア `tools/netgd-recv/src/recv_core.c` を変更せず呼ぶ）、`src/nm_net.h`（ネットワークの境界。KOS は `net_kos.c`、ホスト試験は `test/net_host.c` の 127.0.0.1 のソケット）。`net_kos.c` と `nm_netup.c` は **netgd-t2 と共用**（t2 の Makefile が `menu_net_kos.o`・`menu_nm_netup.o` としてコンパイルする。t2 の `src/net_kos.c` は無くなった）。

### BBA の立ち上げ（DHCP なし、実機未検証）

以前の `net_init(0)`（DHCP を待つ）は PC と Dreamcast を直結したケーブルでは返ってこない。netgd-t2・`tools/g2bench` と同じ手順に替えた（手順と時間の上限は `src/nm_netup.c`、KOS の呼び出しは `src/net_kos.c`）：

1. IP を決める：dcload-ip から起動したときはその IP と PC の IP、それ以外は固定 IP（既定 **192.168.10.2**、`make NM_IP=…`）。ネットマスク 255.255.255.0、PC（ゲートウェイ）は x.y.z.1。**PC 側は 192.168.10.1/24 などを手で設定する**。
2. `eth_init()` でドライバを登録し、すべての netif に IP を入れる（netif が 0 個 =「BBA not found」）。
3. `net_init(0)` をスレッドで動かし **30 秒まで**待つ（BBA のドライバ自身がリンクを 10 秒待つ）。`-1` が返ったら「No link: check the cable and restart the console」で**終わり**（Y の表示も消え、Y を押してもこのメッセージが出るだけ）。KOS 2.3 の `bba_if_start()` はリンク待ちに失敗しても rx スレッドを止めず `bba_rx_thread` を残すので、2 回目の `net_init()` は `assert(bba_rx_thread == NULL)` で abort する（`nm_netup.h` の `init_again`）。ケーブルを挿してから本体を再起動する。30 秒で返らなければ「No network link yet (Y: wait again)」：次の Y では 2 つ目の `net_init` を起こさず、同じスレッドをもう 30 秒待つ（それでも返らなければ「Network start hangs: restart the console」）。
4. 既定のデバイスに IP を入れ直す（ドライバが flashrom の ISP 設定を読むことがあるため）。PC の ARP を **8 秒まで**（答えがなくても失敗にしない）。
5. 各手順は「Starting network ...」の画面の 7 行目から 1 行ずつ出る。どの待ちにも上限があり、無限に待つループは無い。

ホスト試験（`menu_host selftest` の U11）は、偽の KOS 操作と仮想時計で手順の順番・時間の上限・エラー文・やり直しを確かめる。KOS の呼び出し自体（`eth_init`・`net_init` のスレッド・`net_arp_lookup`）は netgd-t2 の実績（R175・R178 の g2netbench）と同じだが、**`net_init` が失敗した後の 2 回目の `net_init` は実機で試していない**。

## 初回確認リスト（実機、上から順に）

最初は**捨てても困らない SD カード**で。

1. 起動：`netgd-menu.cdi` を SD のフォルダ `01` に入れて電源を入れる。BIOS からメニューが起動するか（H1：`INIT_CDROM` を外した KOS アプリがイメージから起動でき、`fw_xfer`（生 ATAPI）と `g1ata` が両方動くか）。
2. 画面：53 桁が収まるか。PAL（50 Hz）・VGA でも（H10：`plat_kos.c` の `X0`・`Y0` で余白を調整）。右上に `fw 5.20.0` のようにファームの版が出るか。
3. 一覧：番号フォルダが出るか。タイトルが正しいか。100 本で走査にかかる時間（H5）。
4. 起動：A で `0x52` が通り、READY になり、BIOS に戻って「プレイ」で起動するか（H2：BIOS が新しいディスクを認識するか。UNIT ATTENTION の扱い）。
   - **H2 の 2 変種（両方を試す）**：変種 A（既定、`make`）＝ `52 82` の成功の直後に BIOS へ渡す。変種 B ＝ `make NM_HANDOFF_TUR=1`（TEST UNIT READY で READY を確かめてから渡す。待ちが長引くと「Drive not ready」の画面が出る）。どちらで BIOS が新しいディスクを認識し、「プレイ」で起動するかを記録する。A で認識しなければ B、B で古い目次のままなら A が原因。ホスト試験は両方の組み立てで通る（`test/run_tests.py`）。実機では変種 A（既定）で dcload-ip からの起動後にゲームが起動した（R245 M1・M2、ファームは rstgrace）。変種 B は実機未確認。
5. 再起動方式（情報画面で切り替え）：`arch_reboot()` が G1 のハードリセットを出すか。`reset_goto=1` のカードでメニューに戻ってしまわないか（H3、ファームのログ「hard reset」）。
6. イメージをマウントしたまま、セカンダリの読み出しが正しく通るか（H4）。
7. 同じ番号のフォルダが 2 つあるときにファームがどちらを選ぶか（H8）。
8. `reset_goto`・`open_time`・`detect_time` の表示が `GDEMU.INI` と合っているか。

9. 取り込み（H6、H7、H9）：BBA なしで Y を押して「BBA not found」がすぐ出るか。BBA ありでケーブルを抜いたまま Y：約 10 秒で「No link: check the cable and restart the console」が出て、もう一度 Y を押しても落ちない（net_init を再び呼ばない）か。挿して再起動すれば通るか。取り込み画面を何度も出入りしても空きメモリが減らないか（リッスンソケットは閉じずに使い回す）。直結ケーブル（PC 192.168.10.1/24）で 192.168.10.2 が出て、ARP の行が「PC 192.168.10.1 answered ARP」になるか。`netgd-send push` が最後まで通り、実効速度はどれくらいか（既定 16 KiB × 1 で約 2 MB/s の見込み（R178）、tcpfix 版（既定は同じ 16 KiB × 1）と比べる）。純正 GDEMU で起動したとき `52 00` だけで止まるか（ファームのログ、または gdprobe の記録と比べる）。セッションを閉じた後に `52 82` がすぐ通るか。`tools/netgd-recv/README_ja.md` の初回確認リスト（DMA・FLUSH・FNV 照合・マウント時間）も同じ経路。

KOS 2.3.0 のヘッダで確かめること（CI で通れば確認済み）：`arch_menu()`／`arch_reboot()`（K1）、`bfont` の色設定（netgd-fwupd が使用）、`maple`（netgd-recv が使用）、ネットワーク：`net_init`・`net_default_dev->ip_addr`・TCP の `listen`／`accept`・`O_NONBLOCK`（K2〜K4、`net_kos.c`）。

## 実装メモ（設計の任意の手順 9 と 11。設計書は書き換えていない）

### 手順 9：UDP の探索（実機未検証）

- 取り込み画面を開いている間（`NET_IDLE`／`NET_BUSY`）だけ、UDP 20039 で待つ。`net_start` で開き（開けなくても何も出さない。IP を手で指定すればよい）、`nm_net_stop` で閉じる。TCP のリッスンソケットは `nm_net_stop` では閉じず（accept しないだけ）、次の `nm_net_listen` で溜まった接続を捨ててから使い回す：KOS 2.3 の `net_tcp.c` はリッスン中のソケットを閉じるとき `SO_RCVBUF` で確保した受信バッファ（20 KiB）を解放しないため。
- 要求は `NGTP-DISCOVER 1`（後ろに空白・改行が続いてもよい。`NGTP-DISCOVER 10` や別の版には答えない）。答えは `NGTP-HERE 1 name=NetGD app=<版> state=idle|busy`。`busy` は「PC が TCP でつながっている」（もう 1 台は入れない）。**合言葉と TCP のポートは答えに入れない**（ポートは NGTP の 20039 固定。PC は `--port`）。
- 1 フレームに 1 通だけ見る（`nm_disc_service`）。操作の最中（`RECV_BUSY`）は 1 つの操作が終わるまで答えない。そのとき PC は 2 秒で諦めて `--host` を求める。
- 中核は `src/nm_disc.c`（文字列だけ。ソケットは持たない）。境界に `nm_net_udp_listen`／`nm_net_udp_recv`（待っていなければ 0 を返す）／`nm_net_udp_reply`（最後に受けた相手へ）を足した。KOS 側（`net_kos.c`）は `SOCK_DGRAM`・`recvfrom`・`sendto`・`socklen_t`・データグラムソケットの `O_NONBLOCK` が `KOS-API-UNVERIFIED`。

### 手順 11：箱絵（実機未検証）

- **形式**：ゲームのフォルダの `NETGD.ART`（大文字小文字は問わない）。無圧縮。ヘッダ 16 バイト（`"NGAR"`、版 u16 = 1、幅 u16 = 128、高さ u16 = 128、予約 6 バイト（見ない））＋ 128×128 の RGB565（リトルエンディアン、左上から行順）。計 32,784 バイト。デコーダ無し（読んで並べ替えるだけ）。後ろに余分なバイトがあってもよい。
- **無視するもの**（エラーにも一覧の停止にもしない。絵が出ないだけ）：ファイルが無い／短い／ヘッダの魔法数・版・大きさが違う／読み取りエラー。失敗したフォルダは、カーソルが別の所へ動くまで再試行しない。
- **いつ読むか**：カーソルが同じゲームに 300 ms 止まったら（`nm_art.c`、`NM_ART_DEBOUNCE_MS`）、軽いマウントのまま 1 フレームに 4 KiB ずつ読む（全部で約 9 フレーム。1 回の読み取りで画面が止まらない）。完成するまで出さない。カーソルが動く、情報画面・確認・起動・取り込みに移ると、すぐ消す／読みかけを閉じる（起動・取り込み・BIOS への確認の前に `nm_art_cancel`：FatFs のファイルを閉じてからボリュームを外す）。
- **置き場所**：メモリは `nm_ui_t` の中の 32 KiB 1 枚（`nm_art_t`）だけ。画面は既存の 53×20 のマス目の右端の 11 桁×6 行（桁 42〜52、行 2〜7）を空けて、その上に 128×128 を直接描く（`nm_plat_set_art()`。KOS は `vram_s` へ書く）。マス目の層に画像は混ぜない。絵が一度でも出たら、一覧の行は題名 30 桁（絵が無いゲームの上でも。行が伸び縮みしない）に狭め、絵のブロックのマスは空白・通常属性に保つ（ホスト試験が毎回検査：`dirty=0`）。プラットフォームは絵を変えるとき、そのブロックのマスを描き直してから絵を描く（消した絵が残らない）。絵が一度も出ていないとき（`NETGD.ART` が 1 つも無い SD カード）の画面は従来と同じ。
- **PC 側**：`netgd-send push --art` と `netgd-send art`（`tools/netgd-send/README_ja.md`）。絵の変換は PC で行い、Dreamcast は縮小も色変換もしない。
- KOS：新しい API は使っていない（`vram_s`・FatFs・`bfont` は既存の使い方のまま）。`KOS-API-UNVERIFIED` は増えない。
- 実機で見ること：絵が出るまでの時間（32 KiB を 4 KiB ずつ読むので H5 の 1 コマンドの時間次第）、カーソルを速く動かしたときに読みかけで固まらないか、PAL・VGA で右端の 11 桁（132 px）に絵が収まるか（H10）。

## 独立レビュー（R104）の指摘への対応（実機未検証）

- **指摘 1（BBA）**（※ fix/menu-net で手動の立ち上げに置き換え。上の「BBA の立ち上げ」）：`net_kos.c` が `net_init` の前に `bba_init()`（ヘッダがあれば `la_init()`）を呼ぶ。第 2 の Y で、IP が無ければ `net_dhcp_request` をやり直す。DHCP の前に「Starting network ...」を描く。`KOS-API-UNVERIFIED`：`bba_init`・`la_init`（と `__has_include` による有無の判定）・`net_dhcp_request`（引数の有無）・`net_init` の引数。
- **指摘 3（TUR）**：上の `NM_HANDOFF_TUR`（既定 0 = TUR を送らない）と、初回確認リストの H2 の 2 変種を参照。ホスト試験は両方の組み立て（`menu_host`・`menu_host_tur`）で通る。
- **A**：待機中（要求が来ていないとき）に新しい接続が来たら、古い接続を閉じて新しい方に替える（`ngtp_srv.c`）。新しい接続は HELLO からやり直す。書き込みセッションはそのまま。
- **B**：一覧で同じフレームに複数のボタンが来たら、遷移は 1 つだけ（優先順は A・Y・X・START。どれも無いときだけカーソルが動く）。情報画面は B が A より先。
- **C**：セッションを閉じる命令が失敗しても、ファームの状態（`fw_status`）がセッション終了を示していれば、一覧に戻って「The end command failed, but the session is closed」と出す。まだ開いている、または答えが無いときは、これまでどおり「Could not close the session: reset the console」で止まる。
- **D**：「Stop safely」の B で操作が止まったあと、その B が押されたままの間は B を無視する（取り込み画面まで閉じない）。
- **E（直していない）**：`EWOULDBLOCK` のたびに `thd_sleep(1)` するので、速度の上限は約 800 KB/s とみられる。実機（H6）で測ってから、待ちを短くするか `select` 相当にするかを決める。
- **F（直していない）**：番号が重複するフォルダがあるとき、メニューの表示とファームがマウントするゲームが食い違いうる（H8）。実機でファームの選び方を確かめてから、メニュー側を合わせる。
