# netgd-mgr：NetGD マネージャの Dreamcast 側サーバ

Dreamcast で動く HTTP/1.1 + JSON のサーバ。BBA の直結ケーブル（PC 192.168.10.1 ／ DC 192.168.10.2、ポート 80）で、
PC 側の `tools/netgd`（CLI・GUI・MCP）から SD カードと VMU を操作する。
API の正は **`docs/design/netgd-manager.md`**（参照実装 `tools/netgd/tests/fake_dc.py`）。この README は作りと使い方だけ。

**状態（2026-12-04）：KOS ビルドは警告なしで通る。PC 上のホスト版で単体テストと HTTP テストが通る。実機では何も確かめていない。**

## 起動のしかた

| 形態 | 起動 | できること |
|------|------|------------|
| 単体 | `make cdi` で作った `netgd-mgr.cdi` を SD のフォルダに置き、GDmenu から起動 | HTTP だけ（イメージは `PUT .../data` で送る） |
| dcload | `dc-tool-ip -t 192.168.10.2 -x netgd-mgr.elf` | HTTP に加えて、イメージのファイルを `/pc/` から DC が直接読む（`sources: "pc:/pc/..."`、`POST .../pull`） |

- IP は固定（DHCP を待たない。セーブマネージャ `net.c` と同じ上げ方）。dcload のときは dcload の IP を使い、dcload のコンソールと `/pc/` を `fs_dclsocket` に引き継ぐ。
- 画面：版と IP、SD セッションの状態（ARM の残り秒）、最後の要求、許可の確認（**A：許可／B：拒否**）、「Dreamcast をリセットしてください」。**START** で「この起動中は全部許可」（`GDEMU.ini` の書き込みは対象外）。

## SD 書き込みセッション

1. 最初の `/api/sd/*` 要求（か `POST /api/session/arm`）で、G1 バス保護を外す → `E0 03` VERSION（`FW_CAP_SDW` が無ければ `503 no_sdw`）→ `E0 10 "NGSW"` に 600 秒で ARM → INFO で armed を確かめてから初めてデバイス 1 に触る → FAT32 を速いマウント（netgd-recv R217）。
2. 作業スレッドが 30 秒ごとに INFO（`E0 13`）を出してファームの無通信タイムアウトを延ばす。armed でない・拒否数が増えた → `lost`。以後 SD 要求は全部 `409 rearm_needed`。FatFs は**入出力なしで**忘れる（閉じたデバイス 1 に触ると KOS g1ata が止まるため）。
3. `POST /api/session/end`：未完了のアップロードの `~NGTMP.$$$` を消す → アンマウント → DISARM（`E0 11`）→ 画面に「Dreamcast をリセット」。b4 はリセットのあとでしかカードを読み直さない。

## ガード（DC 側で必ず守る）

`/`・`/NETGD.BIT`・`/NETGD.OGF`・`/01` とその中・マウント中のイメージのフォルダ・自分のフォルダ（単体起動のとき）は、変更（書き込み・作成・名前変更・削除）しない。それらを中に含むフォルダは削除・名前変更しない。`/GDEMU.INI`・`/GDEMU.CFG` は `force=1` + DC の A のときだけ。再帰削除で 64 を超えるときは DC の A。パスは ASCII だけ、`..` なし。

マウント中のフォルダ：b4 にはそれを答えるコマンドが無いので、`GDEMU.INI` の `reset_goto`（b4 が起動するフォルダ）、無ければ `GDEMU.CFG` の `image=`（netgd-recv の `ngfs_default_image`）。どちらも無ければ b4 は 01 を起動する（01 は元から守られている）。ファームの許可リストは別に、マウント中のイメージのクラスタへの書き込みを拒否する（INFO の `refused`）。

## ファイル

| ファイル | 内容 |
|----------|------|
| `src/main_kos.c` | KOS の起動、BBA を上げる、スレッド、画面ループ |
| `src/plat_kos.c` | KOS の時計・ソケット・`/pc/`・画面（BIOS フォント）・パッド・FatFs の時計 |
| `src/mgr_http.c` | HTTP サーバ（1 接続 1 要求、`Content-Length` の本体だけ、送受信は 16 KiB 以下）、ルータ |
| `src/mgr_json.c` | JSON の書き出しと読み取り |
| `src/mgr_core.c` | 鍵、イベント（`/api/events`）、ジョブ、許可（A／B）、作業スレッド、`/api/info` |
| `src/mgr_session.c` | ARM・keepalive・lost・再 ARM・終了 |
| `src/mgr_guard.c` | パスの規則とガード（netgd-recv の `ngfs_norm_path` の上） |
| `src/mgr_sd.c` | ls／stat／statfs／probe／範囲の GET・PUT（`~NGTMP.$$$` → 名前変更）／mkdir／rename／delete／verify |
| `src/mgr_image.c` | イメージのジョブ（netgd-recv と同じ置き方：`NETGD.MF`・`NETGD.CKP`・連続確保・8 MiB ごとの確認点・`.NGP` → `.GDI`） |
| `src/mgr_ui.c` | 画面と A／B／START（netgd-recv の `ng_btnguard` で「離したのを見てから」数える） |
| `src/mgr_vmu.c` | VMU：取り込んだセーブマネージャ（`third_party/savemgr`）の答えを仕様の形に直す（エラーの形、許可、イベント、引数） |
| `src/vmu_kos.c` | KOS の VMU（セーブマネージャの `store.c`：変わったブロックだけをデータ → FAT → ディレクトリ → ルートの順に書き、読み直して確かめる） |
| `third_party/savemgr/` | vmu-workbench の `dc/savemgr` から写したもの（`VENDORED.txt`、320275f、MIT） |
| `host/` | ホスト版：イメージファイルの上の FatFs、`/api/test/*`（ボタン・ARM 喪失・画面・シミュレータの数） |
| `test/test_unit.c` | C の単体テスト（パス・ガード・JSON・要求の解析・ルートを直接呼ぶ） |
| `test/test_http.py` | ホスト版を起動して `http.client` で API を通しで試す（`tools/mksdcard --small` のカードから FAT32 イメージを作る） |

netgd-recv の `ngfs.c`・`ngblk.c`・`diskio.c`・`dev_kos.c`・`fwctl.c`・`fwxfer_kos.c`・`manifest.c`・`crc32.c` と FatFs は `../netgd-recv` から**その場でコンパイルする**（写さない。オブジェクトは `build/` に出す）。ホスト版は netgd-recv のテスト用の `test/dev_file.c`（カード）と `test/fwctl_sim.c`（NetGD b4 のファームのモデル）を使う。

## VMU

`/api/vmu/...` はセーブマネージャ（vmu-workbench `dc/savemgr` の `vmuapi.c`／`vmucore.c`／`store.c`、320275f）をそのまま使い、`src/mgr_vmu.c` が仕様の形に直す：

- エラー：`{"error": メッセージ, "code": c}` → `{"error": 仕様のコード, "message": ...}`（`no_space` → `507 vmu_full` など）。
- 書き込み：セーブマネージャが RAM で組み立てて止めた操作（202）を netgd-mgr の許可（`/api/approvals/{id}`、`approval` イベント）にする。DC の A で `store_commit_if`（版が同じときだけ書く）、B で拒否。START の「全部許可」中は待たずに書いて `200`。
- 引数：`type`・`protected`・`overwrite`（既定 0）・`keep_date` をセーブマネージャのヘッダ・引数に直す。
- VMU の抜き差しは画面のスレッドが 0.5 秒ごとに見て `vmu` イベントにする。セーブマネージャ自身の `/api/events?id=` は出さない（`/api/events` は仕様のもの）。
- 仕様と違うところ：`copy` の結果の `copied` は名前の並びでなく数（セーブマネージャが名前を残さない）。

## ビルド

```powershell
cd tools\netgd-mgr
.\build.ps1                 # netgd-mgr.elf（DreamSDK、H:\DC\tools\dc-bba-tools の Invoke-DreamSdkBash）
.\build.ps1 -Cdi            # + netgd-mgr.cdi（単体起動用）
.\build.ps1 -NetIp 192.168.10.2
```

ホスト版とテスト（gcc と Python 3）：

```sh
make -f Makefile.host           # build/netgd-mgr-host(.exe), build/test_unit(.exe)
make -f Makefile.host test      # 単体テスト + HTTP テスト
```

ホスト版を手で動かす：

```sh
build/netgd-mgr-host mkimage sd.img 128 1024
build/netgd-mgr-host import sd.img <フォルダ>
build/netgd-mgr-host serve sd.img --port 8080 --mode dcload --pc-root <"/pc/" にするフォルダ>
```

## 実機でしか確かめられないこと

- KOS の TCP で 1 MiB の範囲を 16 KiB ずつ受けて安定するか（不安定なら `MGR_MAX_RANGE` を下げる。PC は `/api/info` の `limits` を見る）。
- dcload の下で BBA（KOS の網）と `fs_dclsocket` が同居できるか（`/pc/` の引き取り）。
- 600 秒の ARM と 30 秒の INFO で無通信タイムアウトが本当に延びるか（`left_s`）。
- KOS のスレッド 5 本（受付・HTTP 3・作業）と g1ata の鍵の組み合わせ。デバイス 1 が答えないときは dev_kos.c の 60 秒の見張りが `arch_abort` する。
- 画面の表示とパッド（A／B／START）。
- VMU の読み書き（maple）と、HTTP のスレッドから VMU を読むときの待ち（`/api/info` が初回は VMU を全部読む）。
- `make cdi` の CDI は mkdcdisc の既定でデータトラックを詰め物で埋めるので約 740 MB（セーブマネージャと同じ）。`make cdi CDI_FLAGS=-N` で小さくなるが GDEMU では未確認。

## 誰の要求を受けるか（仕様 §3.1）

認証は無い（直結前提）。その代わり DC は次を必ず確かめ、外れた要求は `403 forbidden` にする。

- `Host` は IP アドレスそのもの（DNS リバインディング対策）。ブラウザのページからの要求（`Origin`）は PC 上のもの（`localhost`・`127.0.0.1`）と DC 自身だけ（CSRF 対策）。CORS のヘッダもそのときだけ返す（`*` は返さない）。
- 最初に要求した PC のアドレスだけを、netgd-mgr が終わるまで受ける。画面の `PC:` と `/api/info` の `client` に出る。外すのは DC のパッドだけ：X を 2 秒押し続ける（次に要求した PC が持ち主になる。API からは外せない）。
- 黙った接続は 10 秒（ヘッダ）／15 秒（本体の 1 回の受信）で閉じる。
- アップロード中・途中で切れたときの `~NGTMP.$$$` は `GET /api/sd/ls` に出さない（`all=1` で出る）。
- 8.3 の別名（`SONICA~1` のような名前）を通した変更は断る（`reason: "alias"`）。

テスト：`make -f Makefile.host test`（単体テスト、パーサのファザ `test/test_fuzz.c`、HTTP テスト）。
