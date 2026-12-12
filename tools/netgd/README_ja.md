# netgd（NetGD マネージャの PC 側、`netgd` コマンドと Python API）

BBA（ブロードバンドアダプタ）でつないだ Dreamcast の **NetGD の SD カード**と **VMU** を、PC から操作する。
相手は Dreamcast で動く `netgd-mgr`（`tools/netgd-mgr`、HTTP/1.1 + JSON、ポート 80）。API の仕様は `docs/design/netgd-manager.md`。

> **実機の状況（`docs/research/LOG.md`。ここに無いものは実機未確認）**
> - 確認済み：netgd-mgr を相手に `start`（dcload-ip）・`info`・`ls`・`mkdir`・`mv`・`put`・`get`・`df`・`vmu ls`／バックアップ・`send`（GDI）・保護の拒否（R219、GUI・MCP の一部も）、`ls --titles` と CDI の `send`（R220）、
>   `install-mgr`（A で目印、単体起動で保護）と VMU の書き込み・削除・書き戻し（R221。A／B／時間切れ）、cue/bin の `send` と中断からの再開（R228・R235・R244）、PUT のパイプライン（R243）、
>   dcload の下の `start --elf`・`end --exit`（R261）。GUI は `README_gui_ja.md`。
> - 未確認：CCD・MDS・ISO の変換（`convert`、R248）、64 を超える削除と `GDEMU.ini` の書き込みの A、コピー禁止のセーブの `vmu copy` の拒否。
>
> SD カードに書く道具なので、最初に試すときは**捨ててよいカード**を使い、ときどき chkdsk すること。

GUI（`README_gui_ja.md`）と MCP サーバ（`mcp/README_ja.md`）は、このパッケージの Python API の上に作られている。

## 用意

- Python 3.10 以上（Windows は `py -3`）。**標準ライブラリだけ**。インストールは不要。
- イメージの検査とマニフェストは `tools/netgd-send` の `netgd_send` を使う（同じリポジトリにあれば自動で読む。別の場所なら環境変数 `NETGD_SEND_PATH`）。
- 直結ケーブル：PC 192.168.10.1 ／ Dreamcast 192.168.10.2（既定）。
- dcload から起動するなら DreamSDK の `dc-tool-ip`（`DC_TOOL_IP` か `DREAMSDK_HOME`、無ければ `C:\DreamSDK`、`PATH` の順に探す）。

```
cd tools\netgd                  # このリポジトリの中の tools\netgd
py -3 -m netgd --help
py -3 -m netgd info
```

## 起動のしかた（Dreamcast 側）

| 形 | 方法 | 違い |
|----|------|------|
| 単体 | GDmenu から `netgd-mgr` の CDI を起動（R220 実機確認） | HTTP だけ。イメージは PC が HTTP で送る |
| dcload の下 | `py -3 -m netgd start`（dcload-ip の画面で待っている Dreamcast に `dc-tool-ip -t 192.168.10.2 -x netgd-mgr.elf` を送る） | 今の KOS 版の netgd-mgr は **HTTP だけ**（`pc_sources: false`。DC が `/pc/` から直接読む経路は使わない、`tools/netgd-mgr/README_ja.md`） |

`netgd start` は、まず `GET /api/info` で動いているか確かめ、答えが無ければ ping を見てから `dc-tool-ip` を**裏で**起動し、最大 20 秒待つ。
`dc-tool-ip` はそのまま動き続ける（DC のコンソールと `/pc/` のファイル置き場）。ログは `%LOCALAPPDATA%\netgd\logs\`、状態は `%LOCALAPPDATA%\netgd\launch.json`（`/pc/` がどのドライブか）。

- `--pc-dir D:\games`：`dc-tool-ip` の作業フォルダ。**このドライブが `/pc/` になる**（`/pc/` を使える netgd-mgr の場合は、他のドライブのファイル、空白・日本語を含むパスのファイルは自動で HTTP で送る）。
- `--elf`：`netgd-mgr.elf`（既定は `NETGD_MGR_ELF`、無ければ `tools/netgd-mgr/netgd-mgr.elf`）。

## コマンド

共通：`--host IP`（既定 192.168.10.2、`NETGD_HOST`）、`--lang en`（英語。`NETGD_LANG=en` でも）、`--json`（機械向けの出力）、`-q`（進み具合を出さない）、`--timeout 秒`、`--retries N`、`--put-inflight N`（アップロードの範囲を答えを待たずにいくつ送るか。既定は Dreamcast の `limits` の値（2）、`1` で R238 より前と同じ 1 つずつ。`NETGD_PUT_INFLIGHT` でも）。

| コマンド | 内容 |
|----------|------|
| `start` | netgd-mgr を探す／dcload の下で起動する |
| `info` | 版、SD 書き込みセッションの状態、マウント中のイメージ、空き、保護されているもの、VMU |
| `send IMAGE [--slot auto\|N \| --name 名前] [--title 題名] [--art 絵] [--mode resume\|new\|overwrite] [--via auto\|http\|pc] [--no-verify] [--allow-fragmented]` | `.gdi` / `.cdi`、または Redump の GD-ROM の `.cue`（と全部の `.bin`）を SD に書く。**途中で止まっても同じコマンドで続きから**（`NETGD.CKP`。cue は下の「cue/bin を送る」） |
| `convert IMAGE OUTDIR [--force]` | **Dreamcast なし**で `.ccd` / `.mds` / `.iso` を OUTDIR に変換する（`disc.cdi`、または GD の cue の組 `disc.cue`・`track01.bin`・`track02.raw`・`track03.iso`、と `name.txt`）。カードリーダーで入れる人向け。下の「CCD・MDS・ISO」 |
| `install-mgr [netgd-mgr.cdi] [--slot auto\|N \| --name 名前]` | **netgd-mgr 自身を SD に入れる**：CDI を送り（`send` と同じ。既にあれば送らない）、そのフォルダに自身の目印 `NETGD-MGR.TAG` を付ける（**Dreamcast で A**）。CDI の既定は `NETGD_MGR_CDI`、無ければ `tools/netgd-mgr/netgd-mgr.cdi`。下の「netgd-mgr を SD に入れる」 |
| `install-mgr --untag /NN` | そのフォルダの目印を外す（Dreamcast で A）。外すと普通のフォルダとして消せる |
| `ls [PATH] [-l]` | 一覧（`-l`：大きさ、日時、イメージの状態 complete/partial/other、保護） |
| `get REMOTE [LOCAL]` | SD から取得（範囲ごとに CRC を確かめる） |
| `put LOCAL REMOTE [--overwrite]` | SD へ書く（`~NGTMP.$$$` に書いてから名前を変える。範囲ごとに CRC、切れても再送） |
| `rm PATH [-r] [-y]` | 削除（確認あり。64 ファイルを超える再帰削除は Dreamcast で A） |
| `mv SRC DST [--overwrite]` | 名前変更・移動 |
| `mkdir PATH [-p]` | フォルダ作成 |
| `verify PATH [--crc32 XXXXXXXX]` | イメージのフォルダを `NETGD.MF` と照合、またはファイルの CRC32 |
| `df [--exact]` | 空き容量（`--exact` は FAT を数え直す。大きいカードでは 20 秒ほど） |
| `end [--abort] [--exit]` | SD 書き込みセッションを終える（DISARM）。**そのあと Dreamcast をリセット**（GDEMU がカードを読み直す） |
| `vmu ls [SLOT]` | VMU の一覧（スロット、またはファイル） |
| `vmu pull SLOT [NAME] [-o OUT] [--fmt dci\|raw]` | VMU 丸ごと（`.bin`）か 1 ファイル（`.dci`）を保存 |
| `vmu backup [SLOT ...] [--dir D]` | 挿さっている VMU を全部バックアップ（前回と同じ中身なら保存しない） |
| `vmu restore SLOT IMAGE.bin` | 丸ごと書き戻し |
| `vmu push SLOT FILE.dci [--overwrite]` | 1 ファイル追加 |
| `vmu rm SLOT NAME [-y]` | 1 ファイル削除 |
| `vmu copy SRC DST [NAME ...]` | Dreamcast の中で VMU → VMU にコピー（名前なしは丸ごと）。コピー禁止のセーブは名指しすると断り、丸ごとのときは飛ばす |

終了コード：0 成功、1 失敗、2 途中で止まった（同じコマンドで再開できる）、3 確認で「いいえ」。

### 例

```
py -3 -m netgd start --pc-dir D:\games
py -3 -m netgd send "D:\games\Crazy Taxi\Crazy Taxi.gdi"            # 空いている番号フォルダ（02 から）へ
py -3 -m netgd send D:\games\skies.cdi --name SHMUP/SKIES --title "Skies"
py -3 -m netgd send "D:\redump\Game (Japan)\Game (Japan).cue" --slot 20   # cue/bin を変換せずに
py -3 -m netgd ls / -l
py -3 -m netgd ls / --titles      # フォルダのゲーム名（IP.BIN、無ければ name.txt。DC が各イメージを読むので遅い）
py -3 -m netgd verify /02
py -3 -m netgd put GDEMU.ini /GDEMU.INI --overwrite --force       # Dreamcast で A を押す
py -3 -m netgd vmu backup
py -3 -m netgd vmu push a1 SONICADV.dci
py -3 -m netgd end
```

### cue/bin を送る（`send X.cue`、LOG R228）

ファーム（b4、LOG R222）は番号フォルダの Redump の GD-ROM の cue/bin をそのまま出せるので、PC で GDI に変換しなくてよい。

- `.bin` は **cue の `FILE` 行の名前のまま**送る（ファームはフォルダの中をその名前で探す：8.3、無ければ長い名前）。`.cue` は `disc.cue` という名前で、中身は変えずに**最後に**送る（全部そろうまでファームはそのフォルダをイメージと見ない）。`name.txt` は `.gdi` と同じ（高密度領域の最初のデータトラックの IP.BIN の題名、無ければファイル名）。
- 送る前に断るもの（ファームの `common/discimg/src/cue.rs` と同じ）：`REM HIGH-DENSITY AREA` の無い CD の cue、`MODE2/*` などのモード、`WAVE` などの種類、`POSTGAP`、`INDEX 01` の無いトラック、ファイルに収まらないトラック、無い `.bin`、11,760 B を超える `.cue`。名前は ASCII の普通のファイル名だけ（フォルダ部分・`\ / : * ? " < > |`・`name.txt` などは不可）。
- netgd-mgr のイメージ・ジョブは gdi/cdi のマニフェストしか受けないので、cue は**普通のファイルとして**（`put` と同じ範囲ごとの CRC）送る。経路はいつも HTTP（`--via pc` は不可）、`NETGD.MF` は作らない（`verify /NN` のフォルダ検査は使えない。送った後に各ファイルを読み戻して CRC を比べる）、連続確保もしない（b4 は断片化を読める、R213）。
- 再開：同じコマンドで、カードに同じ大きさ・同じ CRC であるファイルは送らない。途中のファイルは DC が持っている位置から続ける（netgd-mgr を起動し直したらそのファイルは頭から）。名前は同じで中身の違うファイル（`track01.bin` のような名前の別のディスク、古いダンプ）があれば**何も書かずに断る**（`exists`、`different_disc`。置き換えるなら `--mode overwrite`）。`--slot auto` は、入っているファイルがすべてこの cue のものと大きさ・CRC まで同じ番号フォルダ（途中・完了）だけを選び直す（`disc.cue` が同じ文でも `.bin` が違えば選ばない）。`--mode new` は空のフォルダだけ、`--mode overwrite` はフォルダを消してから。
- 実機：上の普通のファイルの道（R228）と、新しい netgd-mgr のイメージ・ジョブ（中断 → netgd-mgr の起動し直し → 再開 → `verify` → 起動、R230・R235）を確認。CD 音声のある cue/bin の起動は R244。

### CCD・MDS・ISO（`send X.ccd|.mds|.iso`、`convert`、LOG R248）

ファームは `.gdi`・`.cdi`・GD-ROM の `.cue` しか読まない（変えていない）。ほかの形は **PC で変換**する（`netgd/imgconv.py`、CDI を書くのは `tools/netgd-send/netgd_send/cdiwrite.py`：mksdcard と共用）。

- `.ccd` + `.img`（2,352 B の生のセクタ、`.sub` は使わない）、`.mds`（版 1.x）+ `.mdf`（2,352 B、または 2,448 B でサブチャンネル付き。サブチャンネルは捨てる）→ **CDI**。トラックはどれも元の LBA のまま（MIL-CD は 2 つ目のセッションのファイルシステムが絶対の LBA を使う）。音声と Mode 1 は 2,352 B、Mode 2 は同期と見出しを外して 2,336 B で入れる（ファームは 2,352 B のデータのセクタを Mode 1 として読むので）。各セッションの最初のトラックの前にプリギャップ 150 を足し、ほかのトラックはプリギャップ 0（前のトラックが元のまま持つ）。
- `.img` は前のセッションの終わりの直後に次のセッションが続く（リードアウト・リードインは入っていない）。次のセッションの最初のプリギャップが入っているかどうかはどこにも書かれていないので、`.img` の大きさにちょうど合う置き方を試し、データトラックの最初のセクタの見出し（同期・MSF）で決める。`.mds` のプリギャップは 2 番目以降のトラックの `start_offset` の前にある（libmirage の読み方）、これもデータの見出しで確かめる。
- `.iso` は中の PVD（セクタ 16）で置き場所の LBA を決める。mkisofs `-C a,b` は LBA 0 からの大きさを書くので「ボリュームの大きさ − ファイルのセクタ数」が候補だが、ボリュームの後ろに詰め物があると（cdrtools は 150 セクタ）ずれる。そこで候補（それ、それ + 150、0、45,000、11,702）ごとに、PVD の示す根のディレクトリの位置に自分を指す「.」の記録があるかを確かめ、ちょうど 1 つ合ったものを使う（無い・2 つ以上なら断る）。**45,000** → GD の cue の組（`track01.bin` は LBA 0 の 0 だけの Mode 1 の 300 セクタ、`track02.raw` は 150 + 302 セクタの無音で LBA 450 から、`REM HIGH-DENSITY AREA`、`track03.iso` は ISO そのまま `MODE1/2048`）。**11,702〜44,999** → CDI（1 つ目のセッションに無音の音声トラック 1 本、2 つ目に ISO を Mode 2 Form 1 で。EDC・ECC を計算、mkdcdisc と同じ 2 セクタのポストギャップ）。それ以外（0 = 普通の CD の ISO など）は断る。
- どれも起動のトラック（ISO のセクタ 0、最後のセッションの最初のトラック）に IP.BIN（`SEGA SEGAKATANA`）が無ければ断る（起動しないので）。ほかに断るもの：スクランブルした CloneCD、記述子と合わない `.img` / `.mdf`（大きさ、データの見出し）、MDS の版 2 以降、DVD、サブチャンネルの印と 2,448 B が合わないもの、2,048 B の MDS、`.mdf` が 2 つ以上。
- `send`：システムの一時フォルダ（`netgd-conv-*`）に `disc.cdi` を作って `.cdi` と同じイメージ・ジョブで送り（`NETGD.MF`・再開・`verify`）、送り終わると消す（GD の cue の組は小さい 2 本と `.cue` をメモリに持ち、ISO は `track03.iso` として元のファイルから送る）。変換は毎回同じバイトなので、止まったら同じコマンドで続きから（毎回変換し直す。600 MB の ISO で約 1 分）。`name.txt` は `--title`、隣の `name.txt`、IP.BIN の題名、ファイル名の順。
- `convert`：同じ変換を OUTDIR に書く（`name.txt` も）。OUTDIR に前の結果があれば `--force` が要る。ほかのイメージの記述子（`.gdi`・`.cdi`・`.cue`）があれば断る。
- 実機は未確認（2026-12-09）。

### netgd-mgr を SD に入れる（`install-mgr`）

`netgd send netgd-mgr.cdi --slot N` だけでは、入れたフォルダに目印 `NETGD-MGR.TAG` が無く、GDmenu から単体起動した netgd-mgr は自分のフォルダを守れない（PC から消せてしまう）。目印は普通の `put` では作れない（どのフォルダでも消せなくできてしまうため `403 protected (tag)`）。`install-mgr` がまとめて行う：

```
py -3 -m netgd start                        # dcload から netgd-mgr を起動（または GDmenu から既にある netgd-mgr）
py -3 -m netgd install-mgr --slot 170       # CDI を /170 へ送る → Dreamcast の画面に
                                            #   "Protect /170 as netgd-mgr's own folder (NETGD-MGR.TAG)?"  → A
py -3 -m netgd end                          # → Dreamcast をリセット → GDmenu から NETGD MANAGER
```

- Dreamcast は、そのフォルダが **netgd-mgr の CDI（IP.BIN の題名 `NETGD MANAGER`）1 つと `name.txt`・`NETGD.MF` だけ**のときにしか目印を付けない。ゲームのフォルダ、ほかのファイルがあるフォルダ、`/01`、マウント中のフォルダは A を出す前に断る（`not_mgr`／`protected`）。B か 60 秒の無回答なら何も書かない。「この起動中は全部許可」でも A は省略されない。
- 既に目印があれば何も変えない（A も出ない）。単体起動中の自分のフォルダは守られているので、**netgd-mgr を新しい版に入れ替えるときは dcload から起動して** `install-mgr --slot 同じ番号`（dcload の下では自分のフォルダを守らない）、または `install-mgr --untag /170`（A）→ `rm -r /170` → 入れ直す。
- GUI では「ファイル」メニューか SD の右クリックの「netgd-mgr を SD に入れる...」（CDI と番号フォルダを選ぶ → 確認 → 送信 → 「Dreamcast で A を押してください」）。MCP では `sd_install_mgr`（プレビュー → 了承 → `confirm=true` と `expect` → `pending_approval` なら `vmu_event_status`）。
- 仕様：`docs/design/netgd-manager.md` §9.3。

### VMU 書き込みの実機試験（`hwtest\vmu-write-test.ps1`）

**捨ててよい VMU** で、A／B の許可・時間切れ・書き込み・削除・書き戻しを順に確かめる（PowerShell 5.1）。実機では 2026-12-05 に A1 で全手順合格（手順 10 のコピー禁止は対象のセーブが無く未実施、R221）。各手順で「Dreamcast で何を押すか」と期待する結果を出し、合わなければそこで止まる。

```
cd tools\netgd
.\hwtest\vmu-write-test.ps1 -Slot a1
.\hwtest\vmu-write-test.ps1 -Slot a2 -ProtSlot a1 -ProtName <a1 にあるコピー禁止のセーブ名>    # コピー禁止の拒否も
```

| # | コマンド（`py -3 -m netgd ...`） | Dreamcast で | 期待 |
|---|------|------|------|
| 0 | `info`、`vmu ls a1` | — | VMU が見える |
| 1 | `vmu backup a1 --dir D`、`vmu pull a1 -o before.bin` | —（読むだけ。画面に何も出ない） | バックアップができる |
| 2 | `vmu push a1 NGTEST.vms` | `APPROVAL NEEDED (.. s left):`／`Write to VMU a1 file NGTEST (.. blocks)?`／`A: approve    B: deny    (no answer = deny)` → **B** | 終了コード 1（拒否）。何も書かれない |
| 3 | 同じ | **何も押さない**。残り秒が 0 まで減る（約 60 秒） | 終了コード 1（時間切れ） |
| 4 | 同じ | **A** | 0。`vmu ls a1` に `NGTEST`（2 ブロック） |
| 5 | 同じ（`--overwrite` なし） | 何も出ない | 1（既にある） |
| 6 | `vmu rm -y a1 NGTEST` | `Delete NGTEST from VMU a1?` → **B** | 1。`NGTEST` は残る |
| 7 | 同じ | **A** | 0。`vmu ls a1` に `NGTEST` が無い |
| 8 | `vmu push a1 NGTEST.vms`、`vmu restore -y a1 before.bin` | **A**、`Write VMU a1 (128 KiB image, .. blocks change)?` → **A** | 0、0 |
| 9 | `vmu pull a1 -o after.bin` | — | `before.bin` と `after.bin` が同じ（SHA-256） |
| 10 | `vmu copy a1 a2 <コピー禁止のセーブ名>` | 何も出ない | 1（コピー禁止）。a2 は変わらない |

画面で見ること：質問の行が切れずに読める（1 行 50 文字、長いと 2 行に折る）、残り秒が減る、B と時間切れのあと普通の画面に戻る、A のあと `last: approved vmu.put_file -> 200`。VMU を待っている間に抜き差しすると A でも書かれない（`412`）。

## 安全のための決まり

DC 側（`netgd-mgr`）が名前を見て必ず拒否する（PC も先に確かめるが、正は DC）：

- 消さない・名前を変えない・上書きしない：ルート、`/NETGD.BIT`、`/NETGD.OGF`、`01`（メニュー）とその中、**マウント中のイメージのフォルダ**、netgd-mgr 自身のフォルダ（目印 `NETGD-MGR.TAG` のあるフォルダ。目印を付ける・外すのは `install-mgr` と Dreamcast の A だけ）、それらを中に含むフォルダ。`--force` でも変えられない。
- `GDEMU.ini`（と `GDEMU.CFG`）は読み取り専用。`--force` を付け、さらに Dreamcast で A を押したときだけ書ける。
- パスは ASCII だけ、`..` は使えない。
- VMU の書き込み・削除・書き戻しは、**毎回 Dreamcast で A**（DC の画面の設定で「この起動中は全部許可」にできる。PC からは変えられない）。
- **VMU に書く前に、PC が必ずその VMU を丸ごとバックアップ**する（`%LOCALAPPDATA%\netgd\vmu-backup\vmu_<識別名>\<日時>_<スロット>.bin`、`NETGD_BACKUP_DIR` で変更）。書くときはその内容の ETag を `If-Match` に付けるので、待っている間に VMU を差し替えられたら書かれない（412）。
- コピー禁止の VMU セーブは VMU → VMU にコピーしない（PC へのバックアップと書き戻しはできる）。

SD 書き込みセッション：最初の SD 操作で DC がファームを ARM する（600 秒、30 秒ごとに延長）。何かで切れたら `rearm_needed` になり、`send` は 1 回だけ自動で ARM し直して続ける。終わったら `netgd end` → Dreamcast をリセット（SD に何も書かなかったとき（`ls`・`df`・`get` だけ）はリセット不要：`end` が「SD には書いていません」と言い、Dreamcast の画面も赤くならず `SD session closed (nothing written, no reset)` と出る）。`end` の後に続けたいとき、`rearm_needed`／`session_ended` が出たときは `netgd arm` で始め直す。

## Python から使う（GUI・MCP・スクリプト）

```python
import sys; sys.path.insert(0, r"tools\netgd")   # このリポジトリの tools\netgd（実行する場所に合わせる）
from netgd.client import NetgdClient
from netgd import ops, vmu, launch

launch.start()                                   # 動いていなければ dcload の下で起動
c = NetgdClient()                                # 192.168.10.2:80
print(c.info()["session"])
r = ops.send_image(c, r"D:\games\skies.cdi", slot="auto", progress=lambda d, t, n: print(d, t))
print(r["folder"])
vmu.backup(c)
c.session_end()
```

- 例外は `netgd.client.NetgdError` の下に API のエラーコードごと（`Protected`、`ReadOnly`、`Denied`、`RearmNeeded`、`Exists`、`NoSpace`、`PreconditionFailed` …）。`e.code`（API の `error`）、`e.status`、`e.body`。
- Dreamcast の A 待ちになる操作には `on_approval=lambda info: ...` を渡すと、待ちに入ったときに 1 回呼ばれる（`info["prompt"]`）。
- 一覧は `docs/design/netgd-manager.md` の 14 章。

## exe にする（Python の無い PC で使う、LOG R232）

PyInstaller で GUI とコマンドを **1 つのフォルダ**にまとめる。Python も PySide6 も中に入るので、配る先には何も入れなくてよい。

```
powershell -ExecutionPolicy Bypass -File tools\netgd\packaging\build_exe.ps1
```

- 要るもの（作る PC だけ）：Windows の Python（`py -3`）に PySide6 と PyInstaller。無ければスクリプトが導入コマンドを表示して終了 2。
- 出力：`tools\netgd\dist\netgd\`（`dist\`・`build\` は git に入れない）。最後に `netgd.exe --version` と `netgd-gui.exe --selftest` を自動で試す（`-NoSmoke` で省く）。
- 設定：`packaging\netgd.spec`（2 つの exe が `_internal\` を共有）、入口は `packaging\netgd_gui_entry.py`・`netgd_cli_entry.py`。

| ファイル | 中身 |
|----------|------|
| `netgd-gui.exe` | GUI（`py -3 -m netgd.gui` と同じ。コンソール窓なし）。`--demo`、`--lang en`、`--host`、`--version`、`--selftest` |
| `netgd.exe` | コマンド（`py -3 -m netgd` と同じ。Qt は読まない）。例：`netgd.exe --host 192.168.10.2 ls /`（共通オプションはサブコマンドの前） |
| `_internal\` | Python・Qt・`netgd_send` など。**exe だけ取り出しても動かない**。フォルダごと配る |

- 1 ファイル形式にしない理由：起動のたびに Qt 一式を `%TEMP%` に展開する（数秒、ウイルス対策ソフトも毎回調べる）うえ、2 つの exe がそれぞれ Python と Qt を抱えることになる。
- 大きさを抑えるため、Qt は QtCore／QtGui／QtWidgets だけ（QML・WebEngine・PDF・OpenGL・Direct2D・Qt の翻訳は入れない）。HTTPS は使わないので ssl も外している。Pillow（入っていれば NETGD.ART を JPG などから作れる）は入るが numpy は外す。
- exe の隣に置くと見つけるもの：`netgd-mgr.cdi`（`install-mgr`）、`netgd-mgr.elf`（`start`／GUI の「起動」）、`dc-tool-ip.exe`。環境変数（`NETGD_MGR_CDI`・`NETGD_MGR_ELF`・`DC_TOOL_IP`）があればそちらが先。dc-tool-ip はその次に DreamSDK、`PATH` の順。
- exe からは `.py` の dc-tool（テスト用の偽物）は起動できない（`no_dc_tool` で止まる）。
- 設定・状態の置き場はスクリプト版と同じ（`%APPDATA%\netgd\gui.json`、`%LOCALAPPDATA%\netgd\`）。
- `--selftest`：疑似 Dreamcast で窓を開き、1.5 秒で閉じて終了 0（エラーの箱が出たら 1）。画面の無い所では `QT_QPA_PLATFORM=offscreen` を付ける。
- 2026-12-05 に PySide6 6.12.1 + PyInstaller 6.22.3（Python 3.12）でビルド。フォルダ全体 約 61 MB。`netgd.exe` で疑似 DC（`tests\fake_dc.py`）に `info`・`ls`・`mkdir`・`put`・`vmu ls`・`end` が通ること、つながらないときの日本語のエラー（終了 1）、`netgd-gui.exe --selftest`（Windows の画面と offscreen の両方）を確かめた。実機では `netgd.exe` の `info`・`ls`・`vmu ls` と `netgd-gui.exe` の接続・一覧・VMU の表示を確認（R235）。exe からの `start`・`install-mgr` は実機未確認。

## テスト

```
cd tools\netgd
py -3 -m unittest discover -s tests
```

`tests/fake_dc.py` は仕様どおりに答える疑似 DC（メモリ上の FAT 風の木 + VMU、ガード、ARM 切れ、A／B の許可、通信の化け・切断の注入）。
単体でも動く：`py -3 tests\fake_dc.py 8080` → `py -3 -m netgd --host 127.0.0.1 --port 8080 info`。

| ファイル | 内容 |
|----------|------|
| `tests/test_client.py` | セッション（自動 ARM、rearm、end）、範囲の送受信と CRC、再送・応答の消失、一時名、ガード、許可（A/B、全部許可） |
| `tests/test_ops.py` | イメージ送信（HTTP、`/pc/`、slot auto、中断からの再開、ARM 切れ、化け、空き・断片化・保護） |
| `tests/test_vmu.py` | VMU のファイルシステム、バックアップ先行、ETag、拒否、コピー禁止 |
| `tests/test_install_mgr.py` | `install-mgr`／`selftag`（A のあとだけ目印、B・ゲームのフォルダ・余分なファイルは拒否、A の後の再検査、`--untag`）、`vmu copy`、書かなかった `end` |
| `tests/test_cue.py` | cue の検査（Redump の並び、単一 bin・`PREGAP`、断る形・CD の cue・大きさ）、IP.BIN の題名、cue/bin の送信（名前どおり・`.cue` が最後・中断からの再開・ほかの中身のフォルダ・`.bin` が変わったとき・CLI）。合成のデータだけ |
| `tests/test_imgconv.py` | CCD・MDS（2,352 / 2,448 B、プリギャップの有無）が mksdcard の CDI とバイト単位で同じ、ファームの CDI の読み（`cdi.rs` の写しと、cargo があれば `common/discimg` の `inspect`）、GD / MIL の ISO、断る形、送信・再開・一時フォルダの後始末・`convert`・MCP。合成のデータだけ |
| `tests/test_cli_launch.py` | CLI（日本語／英語、終了コード、確認）、`launch.start`（偽の dc-tool-ip） |

GUI・MCP のテスト（`test_gui_*`、`test_mcp_*`）も同じフォルダにある（PySide6・MCP SDK が無ければ一部は飛ばされる）。
