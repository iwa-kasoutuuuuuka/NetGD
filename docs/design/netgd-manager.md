# 設計書：NetGD マネージャ（`netgd-mgr` HTTP API と PC 側 `tools/netgd`）

状態（2026-12-04）：**API 仕様は確定（ユーザー判断 2026-12-04）。PC 側（`tools/netgd`）と疑似 DC（`tools/netgd/tests/fake_dc.py`）は実装済み・単体テストのみ。DC 側 `tools/netgd-mgr` は未着手。実機では何も確かめていない。**

この文書は 3 者が別々に実装するための契約である：

- DC 側 `tools/netgd-mgr`（C、KallistiOS）：この API を話す HTTP サーバ。
- PC 側 `tools/netgd`（Python 標準ライブラリだけ）：クライアント、操作、CLI。
- MCP / GUI：`tools/netgd` の Python API（§14）を呼ぶ。HTTP を直接話してもよい（その場合もこの文書が正）。

`tools/netgd/tests/fake_dc.py` はこの文書の参照実装（Python）。食い違いがあれば**この文書を直し、疑似 DC とテストを合わせる**。

---

## 1. 概要

`netgd-mgr` は Dreamcast で動く「SD カードと VMU の管理サーバ」。BBA の直結ケーブル（PC 192.168.10.1 ／ DC 192.168.10.2）で、PC から HTTP/1.1 + JSON で操作する。

- **SD カード**：一覧・取得・書き込み（範囲ごとの CRC で再開できる）・フォルダ作成・名前変更・削除・検証、ゲームイメージの書き込み（netgd-recv と同じ連続確保・`NETGD.CKP` での再開・`.NGP` → `.GDI`/`.CDI` の原子的な確定）。
- **VMU**：セーブマネージャ（`H:\DC\tools\vmu-workbench\docs\dc-savemgr-spec.md` §6）と同じ API。書き込み・削除・書き戻しは毎回 DC の A ボタンで許可する。
- **2 つの起動形態**：
  - 単体（standalone）：GDmenu から CDI として起動。HTTP だけ。
  - dcload の下（`dc-tool-ip -t 192.168.10.2 -x netgd-mgr.elf`）：HTTP に加えて、イメージのファイルを dcload の `/pc/` から DC が直接引く（速い経路。`tools/netgd-recv` で 96 MiB を 2 分 19 秒、実機で確認済み）。
    **2026-12-04 から KOS 版では止めている**：KOS の網が BBA を持つあいだ dcload の `/pc/` は同じ BBA を使うので安全でない。`/api/info` の `pc_sources: false`、`pc:` は `409 no_dcload`、PC の `via="auto"` は HTTP にする（§13）。
- **SD 書き込みセッション**：最初の SD 要求で G1 バス保護を外し、ファームの SD 書き込みセッションを ARM（`E0 10`、600 秒）、30 秒ごとに INFO（`E0 13`）で保つ。終わりに DISARM して「Dreamcast をリセット」と出す（b4 のファームはリセットのあとでしかカードを読み直さない）。

## 2. 決めたこと（2026-12-04 ユーザー判断）

| # | 項目 | 決定 |
|---|------|------|
| D1 | 通信 | DC が HTTP/1.1 サーバ（ポート 80）、JSON + バイナリ。認証なし（直結前提。危険な操作は DC の A ボタンとガードで守る） |
| D2 | 起動 | 単体 CDI と dcload の両方。dcload のときだけ `/pc/` 直読み（`src: "pc:..."`） |
| D3 | SD セッション | G1 バス保護の解除 → ARM（`E0 10`、600 秒）→ 30 秒ごとの INFO で維持 → 終了時 DISARM + 「Dreamcast をリセット」。ARM を失ったら SD の要求は全部 `409 rearm_needed` |
| D4 | TCP | KOS の TCP は 32 KiB 以上のフレームで壊れた。**送受信は 16 KiB 以下の単位**。アップロードは範囲（PUT は既定 16 KiB、最大 1 MiB）ごとに `X-CRC32`。KOS 2.3 は `recv()` で窓が空いても窓の更新を送らないので、受信窓（20 KiB）より大きい本体は 4〜6 KB/s に落ちる（R175/R178、2026-12-04 の実機で 256 KiB の範囲が 4.7 KiB/s）。**PUT は 16 KiB ずつ、keep-alive の 1 本の接続で 1 要求ずつ**（応答が開いた窓を運ぶ） |
| D5 | 汎用ファイル | `~NGTMP.$$$` に書いてから名前変更（途中で切れても本物は壊れない） |
| D6 | イメージ | netgd-recv と同じ（`NETGD.MF`・`NETGD.CKP`・連続確保・`.NGP` で書いて拡張子 3 バイトの書き換えで確定） |
| D7 | ガード | DC 側で名前を見て拒否（§9）。`/NETGD.BIT`・`/NETGD.OGF`・`01` とその中・マウント中のイメージのフォルダ・netgd-mgr 自身のフォルダ・ルートは消さない・名前を変えない・上書きしない。`GDEMU.ini` は `force=1` + DC の A でだけ書ける |
| D8 | パス | ASCII（0x20〜0x7E）だけ、`..` なし |
| D9 | 大きな削除 | 再帰削除で 64 ファイルを超えるときは DC の A |
| D10 | VMU | 書き込み・削除・書き戻しは毎回 DC の A。「この起動中は全部許可」は **DC の画面でだけ**切り替えられる（API からは変えられない）。コピー禁止のセーブは VMU → VMU にコピーしない。PC は VMU に書く前に必ずその VMU のイメージを保存する |
| D11 | PC 側 | `tools/netgd`（Python、標準ライブラリ）。イメージの検査・マニフェストは `tools/netgd-send` の `netgd_send` を import して使う（写さない） |
| D12 | 言語 | PC のメッセージは日本語が既定、`NETGD_LANG=en` か `--lang en` で英語。DC の JSON の `message` は英語（PC が `error` コードから訳す） |

## 3. 通信の約束

### 3.1 接続

- `http://192.168.10.2:80`。HTTP/1.1。**keep-alive**（2026-12-04 から）：DC は 1 本の接続で要求を順に受ける（応答に `Connection: keep-alive`）。`Connection: close` の要求、HTTP/1.0（`keep-alive` なし）、本体を読む前に断った要求（`400`・`403`・`411`・`413`・`431` など）、`exit: true` のあとは閉じる（`Connection: close`）。何も来ない接続は 5 秒、または別の接続が処理スレッドを待っているときはすぐに DC が閉じる（PC は閉じられた接続を 1 回だけ開き直す）。DC は続けて届いた要求（パイプライン）も順に読み、順に答える。PC は R238 から PUT の範囲だけをパイプラインする（§3.6）。KOS 版は KOS の `poll()` を使わない（下の §13）。
- DC は要求を 1 つずつ処理してよい。ただし **長い処理（イメージの引き取り・検証・確定）は作業スレッドで行い**、その間も `GET /api/info`・`GET /api/jobs/{id}`・`GET /api/events`・`GET /api/approvals/{id}` には答える（それ以外の SD 要求は `409 busy`）。
- 要求の本体は `Content-Length` 必須（`Transfer-Encoding: chunked` は使わない。無ければ `411 length_required`）。
- DC は本体を **16 KiB 以下の `recv()`** で読み、応答も 16 KiB 以下の `send()` で書く。PC も 16 KiB ずつ送る（`tools/netgd` の `client.py` は `CHUNK = 16384`）。
- **誰の要求を受けるか**（認証は無い：D1。その代わりに次を DC が必ず確かめ、外れた要求は本体を読まずに `403 forbidden`、`reason` = `host`／`origin`／`client`）：
  - `Host` は IPv4 アドレスそのもの（か `localhost`）であること。ホスト名は断る（PC のブラウザを使った DNS リバインディング対策）。`Host` なし（HTTP/1.0）は可。
  - `Origin` があるとき（＝ブラウザのページから）：`http(s)://localhost`・`127.0.0.1`・`[::1]`（PC 上の GUI）か DC 自身のアドレスだけ受ける。それ以外（よそのサイト、`null`）は断る。`Origin` が無くても `Sec-Fetch-Site: cross-site`／`same-site` は断る（PC でたまたま開いたページが DC を操作する CSRF 対策）。`tools/netgd` は `Origin` を送らないので影響なし。
  - **最初に要求を出した PC のアドレスだけ**を、netgd-mgr が終わるまで受ける（LAN の別の機械は `403`、`owner` に持ち主のアドレス）。持ち主は DC の画面（`PC: ...`）と `/api/info` の `client` に出る。持ち主を外せるのは **DC のパッドだけ**：netgd-mgr の画面で X を 2 秒押し続けると持ち主を忘れ、次に要求した PC が持ち主になる（画面に `hold X 2 s: release the PC` と出ている。API からは外せない）。
- CORS：`Origin` が上の「受けるもの」のときだけ、その値を `Access-Control-Allow-Origin` に返す（`Vary: Origin`、`Access-Control-Expose-Headers: ETag, X-CRC32, X-File-Size, X-Offset`）。`*` は返さない。`OPTIONS` には `204`（`Access-Control-Allow-Methods: GET, PUT, POST, PATCH, DELETE, OPTIONS`、`Access-Control-Allow-Headers: Content-Type, If-Match, X-CRC32, X-File-CRC32`）。
- 時間切れ：要求のヘッダは 10 秒以内、本体は 1 回の受信 15 秒・全体 120 秒以内に届かなければ DC は何も実行せずに接続を閉じる（黙った接続が処理スレッドを塞がないように）。`GET /api/events` の待ちは同時に 2 つまで（3 つ目以降はすぐ返る）。

### 3.2 本体と応答の形

- JSON は `Content-Type: application/json`（UTF-8。DC が出すのは ASCII だけ）。バイナリは `application/octet-stream`。
- 成功：`200 OK`（読み・同期の変更）、`201 Created`（新しく作った）、`202 Accepted`（保留：§7 の許可待ち、または §6 の非同期ジョブ。本体の `pending` で区別）。
- 失敗：本体は必ず次の形（追加の欄はコードごとに §3.4）。

```json
{"error": "protected", "message": "/01 is the menu folder", "reason": "menu", "path": "/01"}
```

### 3.3 共通のヘッダ

| ヘッダ | 向き | 意味 |
|--------|------|------|
| `X-CRC32` | 両方 | その要求／応答の**本体**の CRC-32（zlib と同じ。多項式 0xEDB88320、初期値・最終 XOR 0xFFFFFFFF）を 16 進 8 桁。DC は大文字で出す。受け取りは大文字・小文字どちらも可 |
| `X-File-CRC32` | PC→DC | ファイル全体の CRC-32（汎用アップロードの最後の範囲で、任意） |
| `X-File-Size` | DC→PC | ファイル全体の大きさ（範囲の GET） |
| `X-Offset` | DC→PC | 返した範囲の先頭（範囲の GET） |
| `ETag` | DC→PC | VMU イメージの版：`"%08x"`（128 KiB の CRC-32、小文字、引用符つき） |
| `If-Match` | PC→DC | VMU の変更で必須。今の `ETag` と違えば `412 etag_mismatch`、無ければ `428 if_match_required`。引用符はあってもなくてもよい |

### 3.4 エラーコード

| `error` | HTTP | 意味 | 追加の欄 |
|---------|------|------|----------|
| `bad_request` | 400 | 形が不正（JSON が読めない、必須の欄が無い） | |
| `bad_param` | 400 | 引数の値が不正（`offset` が範囲外、大きさの不一致など） | `param` |
| `bad_path` | 400 | パスの規則（§8）違反 | `path` |
| `bad_name` | 400 | VMU のファイル名が不正 | |
| `protected` | 403 | ガード（§9）で拒否。`force` でも変えられない | `path`, `reason` |
| `readonly` | 403 | `GDEMU.ini` などに `force=1` なしで書こうとした | `path` |
| `denied` | 403 | DC で B（拒否）が押された | `approval` |
| `expired` | 403 | 許可待ちが時間切れ（60 秒） | `approval` |
| `copy_protected` | 403 | コピー禁止の VMU セーブを VMU → VMU にコピーしようとした | `names` |
| `forbidden` | 403 | 受けない相手（§3.1：`Host` がホスト名、よそのサイトの `Origin`、持ち主でない PC） | `reason`（`host`／`origin`／`client`）、`owner` |
| `not_found` | 404 | パス・ファイル・ジョブ・許可が無い | |
| `no_vmu` | 404 | そのスロットに VMU が無い | `slot` |
| `method_not_allowed` | 405 | | |
| `exists` | 409 | 既にある（`overwrite=1` なし）、イメージの `new` で中身があるフォルダ | `path` |
| `not_empty` | 409 | 空でないフォルダを `recursive=1` なしで消そうとした | `path`, `files` |
| `not_a_dir` / `is_a_dir` | 409 | 種類の取り違え | `path` |
| `busy` | 409 | 長い処理の途中（イメージの引き取り・検証） | `job` |
| `rearm_needed` | 409 | SD セッションの ARM を失った（§5） | `reason` |
| `session_ended` | 409 | `POST /api/session/end` の後 | |
| `offset_mismatch` | 409 | 範囲の先頭が DC の持っている位置と違う | `have`（汎用）、`index`・`have`（イメージ） |
| `job_state` | 409 | ジョブがその操作を受けられる状態でない | `state` |
| `no_dcload` | 409 | `pc:` の取り込みは dcload の下で、`pc_sources: true` のときだけ | |
| `fragmented` | 409 | 連続領域が取れない（`allow_fragmented` なし） | |
| `game_exists` | 409 | VMU にミニゲームが既にある | |
| `not_mgr` | 409 | `POST /api/sd/selftag`：netgd-mgr だけが入ったフォルダではない（§9.3） | `path`, `why`（`extra`／`unfinished`／`no_cdi`／`title`／`too_many`）、`name`・`title`・`max` |
| `length_required` | 411 | | |
| `etag_mismatch` | 412 | `If-Match` が今の VMU と違う | `etag`（今の値） |
| `too_large` | 413 | 本体が上限を超えた | `max` |
| `crc_mismatch` | 422 | 範囲の本体が `X-CRC32` と合わない（**何も書いていない**。同じ範囲を送り直す） | `expected`, `actual` |
| `file_crc_mismatch` | 422 | ファイル全体の CRC がマニフェスト／`X-File-CRC32` と合わない | `index` / `path` |
| `bad_manifest` | 422 | マニフェストが読めない・規則違反 | |
| `if_match_required` | 428 | | |
| `io_error` | 500 | SD・VMU の読み書きの失敗 | |
| `internal` | 500 | | |
| `no_sdw` | 503 | NetGD でない・答えない（`52 00` の関門、§5.2）／ファームが SD 書き込みセッション（VERSION の bit 5 `FW_CAP_SDW`）を持たない。`message` が理由 | `fw`、`gdemu`、`bus`、`step` |
| `leaving` | 503 | 「戻る」（DC Toolbox のメニューへ）の途中。以後の要求は全部これ | |
| `arm_failed` | 503 | ARM が断られた・INFO で armed にならない・FAT32 をマウントできない | `why` |
| `vmu_unreadable` | 503 | VMU が読めない | `slot` |
| `no_space` | 507 | 空きが足りない | `need`, `free` |
| `vmu_full` | 507 | VMU の空きブロックが足りない | `need`, `free` |

ジョブの中の失敗（`GET /api/jobs/{id}` の `error`）だけで使うもの：`src_io`（`/pc/` の読み失敗）、`verify_mismatch`（読み戻しの CRC 不一致）、`stopped`（中止）。

### 3.5 上限（`GET /api/info` の `limits` に同じ値を出す）

| 名前 | 値 | 内容 |
|------|----|------|
| `chunk_bytes` | 16384 | TCP の 1 回の送受信 |
| `max_range_bytes` | 1048576 | 1 回の PUT／GET の本体（DC は範囲を RAM に受けて CRC を確かめてから書く） |
| `default_range_bytes` | 262144 | PC の既定（GET） |
| `put_range_bytes` | 16384 | PC の既定（PUT：ヘッダと本体が DC の受信窓 20 KiB に入る。D4） |
| `put_inflight` | 2 | R238：1 本の接続で答えを待たずに送ってよい PUT の範囲の数（§3.6）。無い DC（R238 より前）は `keep_alive` が true なら 2 とみなす |
| `keep_alive` | true | 1 本の接続で要求を続けて送ってよい（§3.1） |
| `max_path_bytes` | 240 | パス全体（先頭の `/` を含む） |
| `max_name_bytes` | 127 | 1 要素 |
| `ls_page` | 512 | `ls` の 1 回の最大件数 |
| `delete_confirm_files` | 64 | これを**超える**再帰削除は DC の A |
| `approval_timeout_s` | 60 | 許可待ちの時間切れ |
| `events_timeout_s` | 30 | `/api/events` の待ちの最大 |
| `arm_timeout_s` | 600 | ARM の時間（ファームの無通信タイムアウト） |
| `keepalive_s` | 30 | DC が INFO を出す間隔 |
| `ckp_bytes` | 8388608 | イメージのチェックポイント間隔（`NETGD.CKP`） |
| `space_margin_bytes` | 16777216 | イメージ書き込みの空きの余裕 |

### 3.6 PUT の範囲のパイプライン（R238）

- PC はファイルのアップロード（§11.2 の `offset>0` の範囲）とイメージ・ジョブの範囲（§11.3）を、専用の keep-alive の接続で `put_inflight` 個まで答えを待たずに送る。`offset=0`（確保・G7 の許可）と再開の問い合わせ（`offset=1` の 1 バイト）は今までどおり 1 つずつ。
- DC は受けた順に処理して順に答える（keep-alive のある全ての版がそう：57ed2ba4 から）。範囲どうしは連続（次の範囲の `offset` = 前の範囲の終わり）。
- 受信窓は 20 KiB のまま広げない：KOS 2.3 の TCP は `recv()` で窓の更新を送らず、落ちたセグメントの次を続きとして積む（R178：窓 64 KiB でストリームが壊れた）。範囲（16 KiB + ヘッダ）1 つは窓に丸ごと入り、DC は範囲を読んでから答え（窓の知らせを兼ねる）を出すので、2 つ送っても、DC が待っている範囲の残りを PC が閉じた窓の前で待つことはない。
- 成功（`200`/`201`）でない答え、思っていたのと違う `have`、切れた接続では、PC はその接続の後ろの答えを読み切ってから接続を閉じ、その範囲からいつもの扱い（`offset_mismatch` の `have` から、CRC の誤りは送り直し、など）に戻る。後ろの範囲は DC にとって次でない `offset` なので `offset_mismatch` になるか、DC が受け取って `have` が進んでいる（その成功の答えを使う）。
- PC 側：`NetgdClient(put_inflight=None)`（`None` = DC の `limits` に従う）、環境変数 `NETGD_PUT_INFLIGHT`、CLI の `--put-inflight N`。`1` で今までどおり 1 つずつ。

## 4. 情報：`GET /api/info`

SD に触らない（ARM しない）。いつでも速く答える。

```json
{
  "app": "netgd-mgr", "version": "0.1.0", "api": 1,
  "mode": "standalone",                       // または "dcload"
  "pc_sources": false,                        // pc: の取り込みができるか（KOS 版はいつも false、§13）
  "image_types": ["gdi", "cdi", "cue"],       // POST /api/sd/image のマニフェストの型（R230。無ければ gdi と cdi だけ）
  "ip": "192.168.10.2", "mac": "00:d0:f1:..",
  "client": "192.168.10.1",                   // 受けている PC のアドレス（§3.1。最初の要求の前は null）
  "firmware": {"netgd": true, "proto": 1, "caps": 32, "fwstr": "NetGD b7v14", "sdw": true},
  "session": {...},                           // §5.1
  "sd": {"mounted": true, "fs": "FAT32", "free_bytes": 1234, "total_bytes": 5678,
         "cluster_bytes": 32768, "free_is_estimate": true},   // ARM していなければ null
  "mounted": {"folder": "/02", "how": "default_cfg"},          // §9.2。分からなければ null
  "guard": {"protected": ["/", "/NETGD.BIT", "/NETGD.OGF", "/01", "/02"],
            "readonly": ["/GDEMU.INI", "/GDEMU.CFG"], "mounted": "/02", "self": null,
            "self_folders": [], "self_overflow": false},       // §9.2（2026-12-05 追加。self はその先頭）
  "approval": {"allow_all": false, "waiting": null},          // waiting: 今 DC が出している許可の id
  "busy": null,                                               // 長い処理中ならそのジョブの id
  "limits": {...},                                            // §3.5
  "vmu": [ ... ]                                              // §10.1 のスロットの配列
}
```

`GET /` は簡単な HTML（版と状態の表示だけ。任意）。

`GET /api/debug`（診断用、持ち主だけ・忙しくても答える）：G1 バス保護（`bus.now`、起動時 `bus.boot` と ARM 時 `bus.arm` の before/after/ms、3 = 解除済み）、VERSION の試行・失敗・再試行で回復した回数、最後に失敗した ATAPI コマンド（`last_fail`：止まった段 `step` = idle/drq/bsy/check/drain、`timeout`、終わりの STATUS/ALTSTATUS/ERROR/IREASON/DEVSEL・バイト数・段ごとの ms）、`recover`（失敗後のデバイス 0 選び直し）、最近 8 件の `trace`。DC の画面にも 6 行目にバス保護、11 行目に最後の E0 失敗を出す（2026-12-04 の HW 不具合：E0 03 が netgd-mgr からだけ答えない）。

## 5. SD 書き込みセッション

### 5.1 状態

`session` オブジェクト（`/api/info`、`/api/session/*` の応答）：

```json
{"state": "armed", "timeout_s": 600, "armed_for_s": 42, "left_s": 588,
 "writes": 3, "reset_required": true, "lost_reason": null}
```

| `state` | 意味 | SD の要求 |
|---------|------|-----------|
| `idle` | まだ ARM していない（起動直後） | 受ける：最初の SD 要求で自動的に ARM（§5.2） |
| `armed` | ARM 中、FAT32 をマウント済み | 受ける |
| `lost` | ARM を失った（ファームのタイムアウト、INFO で armed でない、デバイス 1 の失敗） | **全部 `409 rearm_needed`**（`reason` 付き）。`POST /api/session/arm` で直す |
| `ended` | `POST /api/session/end` の後 | 全部 `409 session_ended`。`POST /api/session/arm` でまた始められる |

- `writes`：このセッションで SD に書いた操作の数。`reset_required`：この起動で 1 回でも SD に書いたら `true`（b4 はリセットまでカードを読み直さないので、メニュー・ファームの一覧は古い）。
- `lost_reason`：`timeout`（ファームの無通信タイムアウト）／`not_armed`（INFO で armed でない：DC の外からのリセットなど）／`io`（デバイス 1 が答えない）／`refused`（INFO の拒否数が増えた）。

### 5.2 ARM（DC がすること）

最初の `/api/sd/*` の要求、または `POST /api/session/arm` で：

1. **`52 00` の関門**（純正 GDEMU には `E0` を 1 個も送らない。`mgr_gdemu_probe`・`mgr_fw_netgd`、段階 0・R259・R260）：
   この起動で NetGD と分かっていなければ（`52 00` が 5.20.0 と答えた、か前に `E0 03` が答えた）、G1 バス保護を確かめて
   （`fw_bus_status` が 3 でなければ `fw_bus_enable`）`52 00` GDEMU_VERSION **だけ**を送る。答えが無ければ
   `fw_xfer_recover(2000)`（コマンドは送らない：デバイス 0 を選び STATUS を読み、残りのデータを捨てる）→ 必要ならバス保護を外し直す
   → `52 00` を **1 回だけ**送り直す（最悪で約 8 秒）。
   - 別の版が答えた（純正など）→ `503 no_sdw`（`"not NetGD: 52 00 reports another GDEMU firmware (no E0 command sent)"`、
     `gdemu` に版、`bus`）。答えは覚えておき、次の ARM でも `52 00` を送り直さない。
   - 送り直しても答えが無い → `503 no_sdw`（`"no answer to 52 00 (GDEMU version): no E0 command sent"`、`bus`）。
     覚えないので、次の ARM でまた `52 00` から試す。
   - DC の画面の 5 行目に `ARM refused: not NetGD (52 00)` / `ARM refused: no answer to 52 00`。PC 側（`tools/netgd`）は
     この `message` を先頭に出す（R262 N3）。
   - 単体起動では起動時（`mgr_g1_boot_check`）にも同じ `52 00` を送る（「戻る」を出してよいかの判定）。
2. G1 バス保護を外す（`fw_bus_enable`、netgd-ogfput / netgd-recv と同じ）→ `E0 03` VERSION。失敗したら `fw_xfer_recover` の後に
   1 回だけ送り直す。答えが無い → `503 no_sdw`（バス保護が残っている／`E0 03` に答えない、`step`・`trace`）。
   `FW_CAP_SDW`（bit 5）が無い → `503 no_sdw`（`fw`）。
3. `E0 10 "NGSW"` に 600 秒 → INFO（`E0 13`）で armed を確かめる。armed でなければ**デバイス 1 に触らず** `503 arm_failed`。
4. スレーブの BSY を 3 秒まで見て `g1_ata_init` → FAT32 の**速いマウント**（netgd-recv R217 と同じ）。FAT32 でなければ `503 arm_failed`（`why: "not_fat32"`）、DISARM。
5. 作業スレッドが 30 秒ごとに INFO を出す（ファームの無通信タイムアウトを延ばす）。INFO で armed でない・`refused` が増えた → `lost`。
6. `lost` になったら FatFs をアンマウントし（書きかけのキャッシュは捨てる）、進行中の汎用アップロードとイメージのジョブを止める（イメージは `NETGD.CKP` から再開できる）。

`POST /api/session/arm`：本体なし。`idle`・`lost`・`ended` から ARM して `200 {"session": {...}, "sd": {...}}`。`armed` ならそのまま `200`。`lost` からの再 ARM では FAT を読み直す（速いマウント）。

### 5.3 終了：`POST /api/session/end`

本体（任意）：`{"abort": false, "exit": false}`。

- 長い処理の途中なら `409 busy`。`abort: true` ならそれを止めてから（イメージは再開できる状態で）終える。
- 未完了の汎用アップロードの `~NGTMP.$$$` を消す → `f_sync` → アンマウント → DISARM（`E0 11`）。
- `200 {"session": {"state": "ended", ...}, "reset_required": true, "message": "Reset the Dreamcast so that GDEMU reads the SD card again"}`。DC の画面にも「Dreamcast をリセットしてください」（赤い全画面、§13）。
- **何も書いていないとき**（`writes` が 0＝`reset_required: false`。`ls`・`df` だけで終えたなど）：`message` は `"Nothing was written to the SD card: no reset is needed"`、DC の画面は普通のまま 5 行目に `SD session closed (nothing written, no reset)`（2026-12-05 の実機の指摘：読んだだけで赤い「RESET」が出るのは大げさ。ファームが見ているカードの中身は変わっていないのでリセットは要らない）。
- `exit: true` かつ dcload の下：応答を返してから `exit(0)` で dcload に戻る。単体では無視。
- ARM していなければ（`idle`）何もせず `200`（`reset_required` はその時点の値）。

## 6. ジョブ（長い処理）

イメージの取り込み・確定、検証は時間がかかる。DC は `202` と次の本体を返して作業スレッドで続ける：

```json
{"pending": "job", "job": "j3", "kind": "verify", "state": "running"}
```

### `GET /api/jobs/{id}`（イメージのジョブは `GET /api/sd/image/{id}` でも同じ）

```json
{"job": "j3", "kind": "verify", "state": "running",
 "progress": {"done": 1048576, "total": 734003200},
 "error": null, "result": null}
```

- `kind`：`image` | `verify`。
- `state`：`image` は §11.3、`verify` は `running` → `done` | `failed` | `stopped`。
- `error`：失敗のとき §3.2 の形のオブジェクト。`result`：終わったときの結果（種類ごと）。
- ジョブは DC の RAM にだけある（最後の 8 件まで）。DC の再起動で消える。

### `DELETE /api/jobs/{id}`

中止。次の区切り（64 KiB〜8 MiB）で止まる。`200 {ジョブの状態}`（`state: "stopped"`）。終わっているジョブには何もしない。

## 7. DC での許可（A ボタン）

### 7.1 流れ

許可の要る要求が来たら、DC は画面に内容を出して**すぐに** `202` を返す：

```json
{"pending": "approval", "approval": "a7", "op": "vmu.put_image",
 "prompt": "Write VMU A1 (128 KiB image)?", "expires_s": 60}
```

- 画面：`APPROVAL NEEDED (58 s left):`（残り秒）、`prompt`（空白で折って 2 行まで、1 行 50 文字）、`A: approve    B: deny    (no answer = deny)`。同時に出す許可は 1 つ。別の許可待ちがあるときの新しい要求は `409 busy`。`prompt` は 100 文字以下（2 行に収まる長さ）。
- **A** → DC がその操作を実行する（要求の本体は DC が RAM に持っている。最大 128 KiB + α）。**B** → 拒否。60 秒で時間切れ。
- **60 秒の数え方**（2026-12-05、実機で質問が画面に出ないまま時間切れになった）：数えるのは**質問が DC の画面に出ていた時間**。画面のスレッドが質問を描くたびに前の描画からの時間を足す（1 回に足すのは最大 1 秒、時計が戻ったときは 0）。時計が飛んでも、画面が止まっていても、質問を 60 秒見せる前には切れない。画面に出せないまま（または数え終わらないまま）作ってから 300 秒たった質問は切る。時間切れの `message` に DC の見え方を入れる：`no answer on the Dreamcast within 60 s (on the screen 60 s in 240 frames, first after 30 ms; waited 60 s; clock 60012 ms, steps back 0, forward 0)`。`GET /api/approvals/{id}` には `shown_ms`・`frames`・`age_ms` も出す。VMU の書き込みも同じ数え方（セーブマネージャ自身の 60 秒は 360 秒に延ばし、こちらの時間切れで断る）。
- 実行の直前に条件をもう一度確かめる（VMU の `If-Match`、パスの有無、ガード）。待っている間に VMU が差し替えられたら `412`。
- PC は結果を次のどちらかで待つ（両方使ってよい）：

`GET /api/approvals/{id}`：

```json
{"approval": "a7", "op": "vmu.put_image", "state": "done",
 "status": 200, "result": {"slot": "a1", "etag": "1a2b3c4d"}, "error": null}
```

| `state` | 意味 |
|---------|------|
| `waiting` | 画面に出ている |
| `approved` | A が押され、実行中 |
| `done` | 実行した。`status`（その操作を直接実行したときの HTTP の値）と `result` か `error` |
| `denied` | B。`error = {"error": "denied", ...}`、`status = 403` |
| `expired` | 時間切れ。`error = {"error": "expired", ...}`、`status = 403` |

`GET /api/events?since=<seq>&timeout=<秒>`（ロングポーリング、§7.3）。

### 7.2 何に許可が要るか

| 操作 | 許可 | DC の「この起動中は全部許可」で省略 |
|------|------|------|
| VMU：イメージの書き戻し、ファイルの書き込み・削除、コピー、整理、初期化、ブロックの書き込み | 毎回 | できる |
| SD：再帰削除で、消すファイルが 64 を超える | 要る | できる |
| SD：`GDEMU.ini`（`/GDEMU.INI`・`/GDEMU.CFG`）の書き込み・削除・名前変更（`force=1` が必須） | 毎回 | **できない** |
| SD：目印 `NETGD-MGR.TAG` を付ける・外す（`POST /api/sd/selftag`、§9.3） | 毎回 | **できない** |

「この起動中は全部許可」は DC の画面（START の設定）でだけ切り替えられる。API からは見えるだけ（`/api/info` の `approval.allow_all`）。省略されたときは許可待ちなしで普通の応答（`200` など）になる。

### 7.3 `GET /api/events`

- `since` 省略：`{"seq": <今の番号>, "events": []}` をすぐ返す（番号を知るため）。
- `since=N`：番号が N より大きいイベントがあればすぐ、無ければ `timeout` 秒（最大 30、既定 25）まで待って返す。

```json
{"seq": 12, "reset": false, "events": [
  {"seq": 11, "type": "approval", "approval": "a7", "state": "done", "status": 200, "result": {...}},
  {"seq": 12, "type": "session", "state": "lost", "reason": "timeout"}
]}
```

| `type` | 欄 |
|--------|----|
| `approval` | `approval`, `state`（`waiting` 以外になったとき）, `status`, `result`, `error` |
| `session` | `state`, `reason` |
| `job` | `job`, `kind`, `state`（状態が変わったとき） |
| `vmu` | `slot`, `present`, `etag`（抜き差し・書き込みのあと） |

DC は直近 64 件を持つ。`since` がそれより古ければ `"reset": true`（PC は状態を読み直す）。

## 8. パスの規則（SD）

- 引数 `path=`（クエリ、パーセントエンコード）。デコード後は **ASCII 0x20〜0x7E だけ**。先頭は `/`。区切りは `/`。
- 要素：1〜127 バイト、`\ : * ? " < > |` を含まない、`.`・`..` でない、前後に空白が無い、`.` で終わらない。
- 空の要素（`//`）と末尾の `/` は無視（正規化）。正規化したパス全体は 240 バイト以下。ルートは `/`。
- 大文字・小文字は区別しない（FAT）。新しく作る名前はそのまま（LFN）、既存の名前の綴りは変えない。
- `~NGTMP.$$$` は予約：これを最後の要素にした書き込み・名前変更は `400 bad_path`（`GET /api/sd/ls` には出さない。`all=1` を付けたときだけ出る。削除はできる。途中で切れたアップロードの残りは、同じフォルダへの次のアップロード・フォルダの削除で消え（進行中のものはセッションの終了でも消える）、フォルダの「空でない」の判定にも数えない）。
- 応答のパスは正規化した形（DC が SD で見つけた綴り）。

## 9. ガード（DC 側で必ず守る）

### 9.1 規則

「変更」＝ 書き込み（PUT・イメージ）、フォルダ作成、名前変更（元と先の両方）、削除。読み取りはいつでもできる。

| # | 対象 | 変更 | `reason` |
|---|------|------|----------|
| G1 | ルート `/` | 削除・名前変更しない | `root` |
| G2 | `/NETGD.BIT`・`/NETGD.OGF` | しない（上書きも） | `system_file` |
| G3 | `/01` とその中（メニュー） | しない（中に作ることも） | `menu` |
| G4 | マウント中のイメージのフォルダとその中 | しない | `mounted` |
| G5 | netgd-mgr 自身のフォルダとその中（単体起動のとき） | しない | `self` |
| G6 | 上の G2〜G5 を中に含むフォルダ | 削除・名前変更しない | `ancestor` |
| G7 | `/GDEMU.INI`・`/GDEMU.CFG` | `force=1` + DC の A のときだけ（§7.2）。`force` なしは `403 readonly` | — |
| G8 | 再帰削除で消すファイルが 64 を超える | DC の A（§7.2） | — |

G1〜G6 は `force` でも変えられない（`403 protected`）。`force=1` が意味を持つのは G7 だけ。

**8.3 の別名**：FatFs は長い名前のエントリを自動生成の短い名前（`SONICA~1` など）でも見つける。ガードは名前の比較なので、別名で保護対象に届いてしまう。そこで、8.3 の形で `~` の後ろが 16 進数字だけの要素（`LONGNA~1`、`MYGAME~2.GDI`）を含むパスは**変更を全部断る**（`403 protected`、`reason: "alias"`）。読み取りはできる。本当にそういう名前のファイルは PC でカードを直接触って直す。`~NGTMP.$$$` は当たらない。

### 9.2 マウント中・自身のフォルダの決め方

- `mounted.folder`：(1) ファームから読めればそれ（`how: "firmware"`）、(2) 無ければ `GDEMU.ini`／`GDEMU.CFG` の既定イメージ（netgd-recv の `ngfs_default_image`、`how: "default_cfg"`）。決まらなければ `null`（G4 なし）。
- `guard.self`／`guard.self_folders`：単体起動のとき、netgd-mgr 自身のフォルダ。b4 には GDmenu が起動したフォルダを答えるコマンドが無い（E0 13 INFO・52 00 VERSION にも無い。§15）ので、**目印のファイル `NETGD-MGR.TAG` があるルート直下のフォルダ**を ARM のたびに探す（ルートを 1 回読み、各フォルダはそのエントリの開始クラスタから開いて目印を探す：フォルダ数に比例。最大 32 個）。目印のあるフォルダが 32 を超えたら `guard.self_overflow: true`、画面に出し、そのセッションでは**変更を全部断る**（`403 protected`、`reason: "self_unknown"`。余分な目印をカードリーダーで消してから ARM し直す）。**目印は普通の書き込みでは作れない**：最後の要素が `NETGD-MGR.TAG`（大文字・小文字を問わない）の書き込み・名前変更の先・フォルダ作成・イメージのファイルは `403 protected`（`reason: "tag"`。どのフォルダでも API から消せなくできてしまうため）。作れるのは §9.3 の `POST /api/sd/selftag` だけ（netgd-mgr だけのフォルダに、DC の A で）。`self_folders` が全部、`self` はその先頭（古いクライアント用）。目印が 1 つも無ければ以前どおり既定のイメージのフォルダ（`mounted`）を `self` にする。dcload の下では `null`／`[]`（カードから動いていない）。`make cdi` が目印入りのフォルダ `build/sd/netgd-mgr/` を作る（`tools/netgd-mgr/README_ja.md`）。
- 両方とも ARM のときに決め、`/api/info` の `guard` に出す。PC はこれで事前に確かめてよいが、**正は DC の判定**。

### 9.3 自身のフォルダの目印を付ける：`POST /api/sd/selftag?path=/NN[&remove=1]`（2026-12-05 追加）

PC から `netgd send netgd-mgr.cdi --slot N` で入れただけの netgd-mgr のフォルダには目印が無く、単体起動しても守られない（R220 の実機）。目印を付ける道はこの 1 つだけにして、**「netgd-mgr だけが入ったフォルダ」に「DC の A を押したとき」だけ**付ける。

検査（順に。許可を出す前に全部、A の後にもう一度全部）：

1. `path` はルート直下のフォルダ（`/NAME`。それ以外は `400 bad_path`）。無ければ `404 not_found`、ファイルなら `409 not_a_dir`、イメージのジョブが書いている途中なら `409 busy`。
2. 既に目印があれば何もせず `200 {"path", "tagged": true, "changed": false}`（許可も出さない）。
3. ガード（§9.1）でそのフォルダが変更できること：`/01`（`menu`）、マウント中（`mounted`）、8.3 の別名（`alias`）、目印が多すぎる状態（`self_unknown`）は `403 protected`。
4. 中身が **`.cdi` ちょうど 1 つ**と、あってもよい `name.txt`・`NETGD.MF` だけ。サブフォルダ・ほかのファイルがあれば `409 not_mgr`（`why: "extra"`、`name` に最初の 1 つ。`.NGP`・`NETGD.CKP`（書きかけのイメージ）なら `why: "unfinished"`）。`.cdi` が 0 個か 2 個以上は `why: "no_cdi"`。`netgd send` が作るフォルダ（`DISC.CDI`・`name.txt`・`NETGD.MF`）と `make cdi` のフォルダはこの形。
5. その `.cdi` の **IP.BIN の題名が `NETGD MANAGER`**（§11.1 の `GET /api/sd/title` と同じ読み方。`make cdi` の `mkdcdisc -n`）。違えば `409 not_mgr`（`why: "title"`、`title` に読めた題名か `null`）。
6. カードの目印つきフォルダが 32（`MGR_SELF_MAX`）未満（ルートを 1 回読んで数える）。32 あれば `409 not_mgr`（`why: "too_many"`、`max`）：33 個目を付けると次の ARM で変更が全部断られるため。
7. **DC の A**（§7。`op: "sd.selftag"`、`prompt: "Protect /NN as netgd-mgr's own folder (NETGD-MGR.TAG)?"`）。「この起動中は全部許可」でも省略しない。B・時間切れなら何も書かない。
8. 大きさ 0 の `NETGD-MGR.TAG` を作る（`FA_CREATE_NEW`）。単体起動ならその場で `guard.self_folders` に足す（G5 が効く）。dcload の下では足さない（§9.2：カードから動いていない）。`201 {"path", "tagged": true, "changed": true, "guarded": 単体起動か}`。

`remove=1`：目印を外す（付け間違い、古い netgd-mgr のフォルダを消したいとき）。`/01` は `403 protected`（`menu`）、目印が無ければ `200 {"tagged": false, "changed": false}`。あれば **DC の A**（`prompt: "Unprotect /NN (remove its NETGD-MGR.TAG)?"`）のあと目印のファイルだけを消し、`guard.self_folders` から外す：`200 {"path", "tagged": false, "changed": true}`。目印が多すぎて変更が全部断られている状態（`self_overflow`）でも外せる（そこから抜ける道）。中身の検査はしない（カードリーダーで置いた目印も外せる）。

考えた別の案：(a) 単体起動の netgd-mgr がパッドの操作で「自分のフォルダ」に目印を付ける → b4 では自分がどのフォルダから起動されたか分からない（§15）ので、結局 IP.BIN の題名でカード全体を探すことになり、複数あると選べない。(b) `PUT` で目印を書けるようにして A を求める → どのフォルダにも付けられる（ゲームのフォルダを API から消せなくできる）。採った案は、フォルダを PC が名指しし、DC が中身を確かめ、人が DC で A を押す。目印が付くのは netgd-mgr のフォルダだけで、付けても `remove=1`（A）か dcload の下（G5 なし）で元に戻せる。

PC 側：`netgd install-mgr [netgd-mgr.cdi] [--slot N | --name X]` が、CDI の送信（普通のイメージ送信。既に同じものがあれば送らない）→ `selftag` → A 待ちを続けて行う。`netgd install-mgr --untag /NN` が `remove=1`。

## 10. VMU（セーブマネージャ §6 と互換）

`slot` は `a1`〜`d2`（小文字。大文字も受ける）。不正なら `404 not_found`。

### 10.1 `GET /api/vmu`

`{"slots": [スロット, ...]}`（8 個）。スロット：

```json
{"slot": "a1", "present": true, "readable": true, "formatted": true,
 "etag": "1a2b3c4d", "volume": "1999123112000000", "free": 180, "files": 3}
```

`present: false` のときは `slot` と `present` だけ。`volume` はルートブロックのフォーマット日時 8 バイトの 16 進（VMU の識別名）。

### 10.2 一覧：`GET /api/vmu/{slot}`

`ETag` ヘッダ付き。本体はセーブマネージャの `api_list` と同じ：

```json
{"slot": "a1", "etag": "1a2b3c4d", "formatted": true, "free": 180, "files": [
  {"dirSlot": 0, "name": "SONICADV_INT", "type": "data", "typeByte": 51, "protected": false,
   "firstBlock": 199, "blocks": 10, "headerOffset": 0, "date": "2026-10-12T21:30:05",
   "fragmented": false, "readable": true, "header": true,
   "desc": "SONIC ADVENTURE", "descHex": "...", "longDesc": "...", "longDescHex": "...",
   "appId": "...", "icons": 2, "animSpeed": 8, "crc": "ok"}]}
```

`desc`／`longDesc` は ASCII 以外を `?` にしたもの、`*Hex` は Shift-JIS のバイト列の 16 進。`crc`：`ok` | `bad` | `none`。

### 10.3 読み

| 要求 | 応答 |
|------|------|
| `GET /api/vmu/{slot}/image` | 131072 バイト、`ETag` |
| `GET /api/vmu/{slot}/file/{name}?fmt=raw` | ファイルの中身（ブロック数 × 512）、`ETag` |
| `GET /api/vmu/{slot}/file/{name}?fmt=dci` | DCI（32 バイトのディレクトリ項目 + 中身を 4 バイトごとに逆順）、`ETag` |
| `GET /api/vmu/{slot}/check` | `{"slot","etag","count","problems":[{"code","dirSlot","a","b"}]}`（セーブマネージャと同じ） |

`{name}` はパーセントエンコードした 1〜12 バイト。

### 10.4 変更（全部 `If-Match` 必須、DC の A が要る：§7）

| 要求 | 本体 | 成功の `result` |
|------|------|-----------------|
| `PUT /api/vmu/{slot}/image` | 131072 バイト（ちょうど。違えば `400 bad_param`） | `{"slot","etag"}` |
| `PUT /api/vmu/{slot}/file/{name}?fmt=dci\|raw&type=data\|game&protected=0\|1&overwrite=0\|1&keep_date=0\|1` | DCI か生データ（512 の倍数） | `{"slot","etag","name","blocks","free"}` |
| `DELETE /api/vmu/{slot}/file/{name}` | なし | `{"slot","etag","name","free"}` |
| `POST /api/vmu/{slot}/copy` | `{"to": "b1", "names": ["A", "B"]}`（`names` 省略で丸ごと） | `{"slot": 先, "etag", "copied": [...], "skipped": [...]}` |
| `POST /api/vmu/{slot}/defrag` / `format` | なし | `{"slot","etag"}` |
| `PATCH /api/vmu/{slot}/blocks` | `[u8 ブロック番号][512 バイト]` の並び | `{"slot","etag","blocks"}` |

- `fmt=raw` のとき `type`（既定 `data`）と `protected`（既定 0）を使う。`fmt=dci` のときは DCI の項目の値（URL の `name` が優先）。`keep_date=1` なら DCI の日付を残す、既定は DC の時計。
- 同じ名前があって `overwrite=1` でない → `409 exists`。ミニゲームを 2 つ目 → `409 game_exists`。空き不足 → `507 vmu_full`。
- `copy`：`If-Match` は**コピー先**の ETag。`names` にコピー禁止のファイルがあれば（許可を出す前に）`403 copy_protected`。丸ごと（`names` 省略）ではコピー禁止のファイルを写さず `skipped` に入れる。
- 書き方はセーブマネージャ §8（RAM で組み立て → データ → FAT → ディレクトリ → ルートの順、読み直して確かめる、書く前の退避）。
- 実装の段階：`defrag`・`format`・`blocks` は任意（無ければ `405`）。PC 側（`tools/netgd`）は使わない。

## 11. SD の API

ARM していなければ最初の要求で ARM する（§5.2）。どの要求も `lost` → `409 rearm_needed`、`ended` → `409 session_ended`、長い処理の途中の変更は `409 busy`。

### 11.1 読み

**`GET /api/sd/ls?path=/&start=0&limit=512&classify=0[&all=1]`**（`all=1`：`~NGTMP.$$$` も出す。§8）

```json
{"path": "/", "start": 0, "total": 3, "entries": [
  {"name": "01", "type": "dir", "size": 0, "mtime": "2026-12-01T10:00:00", "protected": true, "class": "complete"},
  {"name": "GDEMU.INI", "type": "file", "size": 120, "mtime": "...", "protected": true},
  {"name": "02", "type": "dir", "size": 0, "mtime": "...", "protected": false, "class": "partial"}]}
```

- 並びは FAT のディレクトリ順。`start`／`limit`（最大 512）で区切る。`total` は全件数。
- `protected`：§9 の G1〜G7 のどれかで変更できないか（`readonly` を含む）。
- `classify=1` のとき、フォルダに `class`：`complete`（`.GDI`/`.CDI` がある）、`partial`（`.NGP` か `NETGD.CKP`）、`other`（netgd-recv の `ngfs_classify`）。
- `mtime` は FAT の日時（秒は偶数）。`path` がファイル → `409 not_a_dir`。
- `titles=1`（2026-12-05 追加）のとき、フォルダに `title`：下の `GET /api/sd/title` の `title`（文字列か `null`）。ファイルには付かない。`titles` なしの応答は今までどおり（`title` を出さない）。

**`GET /api/sd/title?path=/02`**（2026-12-05 追加。ゲームの名前）

```json
{"path": "/02", "title": "SONIC ADVENTURE", "source": "ip.bin", "image": "disc.gdi", "kind": "gdi",
 "ipbin": {"title": "SONIC ADVENTURE", "product": "HDR-0001", "version": "V1.005", "date": "19990909", "region": "JUE"},
 "name_txt": "Sonic Adventure"}
```

- 名前はイメージの IP.BIN（`source: "ip.bin"`）、無ければ `name.txt` の 1 行目（`"name.txt"`）、どちらも無ければ `title`・`source` が `null`。
- IP.BIN の場所：GDI は LBA 45000 のデータトラック（高密度領域の始め。無ければデータのトラック 3、それも無ければ最初のデータトラック）の最初のセクタ、CDI は最後のセッションの最初のトラック（ファームが起動するトラック、`common/discimg` の `cdi.rs` の `boot_track`。DiscJuggler v3／v3.5 の記述子）の最初のセクタ。そこが音声なら IP.BIN は無い。セクタの中の位置は 0・8・16・24 バイト目（2048・2336・2352 の形）で `"SEGA SEGAKATANA "` を探す。題名は 0x80 の 128 バイト、`product` 0x40（10）、`version` 0x4A（6）、`date` 0x50（8）、`region` 0x30（8）。表示できる ASCII に直し、空白はまとめる。
- `image`／`kind`：見たイメージ（フォルダで最初の `.gdi`、無ければ最初の `.cdi`）。無ければ `null`。`ipbin`：IP.BIN が読めなければ `null`。`name_txt`：無ければ `null`。
- 壊れた `.gdi`・CDI（トラックのファイル名に `/` `\` `:`、ファイルの外を指す記述子など）は名前なしで `200`。エラーにしない。
- 費用：毎回フォルダを 1 回読み（ディレクトリの中身の CRC で変化を見る）、前と同じなら RAM のキャッシュ（256 フォルダ、マウントのたびに捨てる）。変わっていれば `.gdi`（最大 8 KiB。それより長いときは途中で切れた最後の行を使わない）と 1 セクタ、または CDI の記述子（ファイルの終わりの数百バイト）と 1 セクタ。長い処理の途中は他の SD 要求と同じく `409 busy`。
- `path` がファイル → `409 not_a_dir`、無い → `404 not_found`。

**`GET /api/sd/stat?path=...`**：`{"path","name","type","size","mtime","protected","reason"}`（`reason` は `protected` の理由か `readonly`、無ければ `null`）。ルートは `type: "dir"`。

**`GET /api/sd/statfs?exact=0`**：`{"fs":"FAT32","free_bytes","total_bytes","cluster_bytes","free_is_estimate"}`。`exact=1` で FAT を数え直す（128 GB で約 20 秒）。

**`GET /api/sd/probe?path=/02`**（イメージフォルダの調査、netgd-recv の `ngfs_probe`）：

```json
{"path": "/02", "exists": true, "nfiles": 4, "has_subdir": false,
 "class": "partial", "has_mf": true, "mf_crc": "1A2B3C4D", "mf_valid": true,
 "ckp": {"state": 2, "files_done": 1, "offset": 8388608, "crc": "...", "mf_crc": "..."}}
```

`mf_crc` は `NETGD.MF` の本文の CRC-32（`Manifest.crc()` と同じ計算）。`ckp` は無ければ `null`、壊れていれば `{"state": -1}`。

**`GET /api/sd/file?path=...&offset=0&length=262144`**

- 本体 = `[offset, offset+length)`（ファイルの終わりで切る）。`length` 省略 = 最大 1 MiB。
- ヘッダ：`X-CRC32`（返した本体の CRC）、`X-File-Size`、`X-Offset`。`offset > size` → `400 bad_param`。`offset == size` → 空の本体。
- フォルダ → `409 is_a_dir`。

### 11.2 汎用の書き込み（再開できる範囲アップロード）

**`PUT /api/sd/file?path=...&offset=N&size=S[&overwrite=1][&force=1]`**、本体 = 範囲（最大 1 MiB）、`X-CRC32` 必須。

- DC は同時に**1 つ**のアップロードを RAM に持つ：`{path, size, tmp, have, crc}`。`tmp` = 同じフォルダの `~NGTMP.$$$`。
- `offset=0`：新しいアップロード。それまでの未完了のもの（別のパスでも）は捨てる（その `~NGTMP.$$$` を消す）。ここで検査する：パス（§8）、ガード（§9。G7 は `force=1` + A）、親フォルダがある（無ければ `404`）、目的がフォルダでない（`409 is_a_dir`）、既にあって `overwrite=1` が無い（`409 exists`）、空き（`507`）。`~NGTMP.$$$` を作る（既にあれば切り詰める）。
- R231：`size` が 1 MiB 以上なら、`offset=0` で `~NGTMP.$$$` を `size` の大きさの**連続した 1 本のクラスタ**として確保し（イメージ・ジョブと同じ `ngfs_alloc_file`。確保は最初の範囲の要求の中で行うので、`contig=1`（「待てる」：R231 以降の PC が大きいファイルの最初の範囲に付け、待ち時間を 180 s にする）があればファイルが FAT の 2,048 セクタ分まで・探索は無制限、無ければ FAT の 128 セクタ分（32 KiB クラスタで 512 MiB）まで・探索 1,024 セクタまで）、データはセクタへ直接、RAM で 128 KiB にまとめて書く（途中で FAT・ディレクトリを書かない）。連続の領域が無ければ・小さいファイルは今までどおり FatFs で伸ばす。プロトコルは同じ（`have` は RAM にまとめている分も数える。最後の範囲で CRC を確かめ、残りを書いてから名前変更）。古い netgd-mgr は `contig` を無視する。電源断で残る `~NGTMP.$$$` は全体の大きさで、中身はカードの古いデータのこともある（名前は変わらず、次のアップロードで消える）。
- `offset>0`：`path`・`size` が持っているアップロードと同じで、`offset == have` であること。違えば `409 offset_mismatch {"have": n}`（アップロードが無ければ `have: 0`）。PC は `have` から送り直す。
- 本体の CRC が `X-CRC32` と違えば `422 crc_mismatch`、**何も書かない**（`have` は変わらない）。
- `offset + len(本体) > size` → `400 bad_param`。
- 途中の応答：`200 {"path","size","have","complete": false}`。
- 最後の範囲（`have == size`）：`X-File-CRC32` があれば全体の CRC と比べる（違えば `422 file_crc_mismatch`、アップロードを捨てる）。`f_sync` → 目的があれば消す → `~NGTMP.$$$` を目的の名前に変える。`201 {"path","size","crc32","complete": true}`（上書きは `200`）。
- 大きさ 0 のファイル：`offset=0&size=0`、本体なし、`X-CRC32: 00000000`。
- G7（`GDEMU.ini`）：`offset=0` の要求が許可待ち（`202`）になる。DC はその範囲を RAM に持ち、A のあとで書く。許可の `result` はその範囲を書いた後の応答（途中なら `{"have": n, "complete": false}`、1 範囲で終わりなら完了の形）。続きの範囲は普通に送る。
- DC の再起動・`lost`・`end` で、RAM のアップロードは消える（`~NGTMP.$$$` は次の `offset=0` かセッション終了で消す）。

**`POST /api/sd/mkdir?path=...[&parents=1]`**：`201 {"path"}`。既にある → `409 exists`（`parents=1` なら `200`）。親が無い → `404`（`parents=1` なら全部作る）。

**`POST /api/sd/rename`**、本体 `{"from": "/a", "to": "/b", "overwrite": false, "force": false}`：同じボリュームの中の `f_rename`。先が既にあれば `409 exists`（`overwrite: true` ならファイルに限り先を消してから。フォルダの上書きはしない）。先が元の中 → `400 bad_path`。`200 {"from","to"}`。

**`DELETE /api/sd/file?path=...[&recursive=1][&force=1]`**：ファイル、またはフォルダ。

- 空でないフォルダは `recursive=1` が要る（無ければ `409 not_empty {"files": n}`）。
- 消すファイルの数（中のフォルダも全部数える）が 64 を超えれば DC の A（§7）。
- 順番：イメージのフォルダは記述子（`.GDI`/`.CDI`/`.NGP`）を最初に消す（netgd-recv の `ngfs_delete_image`）。
- `200 {"path", "deleted": {"files": n, "dirs": m}}`。

**`POST /api/sd/verify`**、本体 `{"path": "/02"}` か `{"path": "/x/a.bin", "crc32": "1A2B3C4D"}` → `202` ジョブ（`kind: "verify"`）。

- フォルダ：`NETGD.MF` の各ファイルの大きさと CRC を確かめる（連続ならファームの VERIFY `E0 12`、そうでなければ G1 で読む）。`result = {"path", "ok", "files": [{"name","size","crc32","expected","ok"}]}`。`NETGD.MF` が無ければジョブは `failed`（`not_found`）。
- ファイル：`result = {"path", "size", "crc32", "ok"}`（`crc32` を渡さなければ `ok: null`）。

### 11.3 イメージの書き込み

netgd-recv（`docs/design/bba-sd-write.md` 5.2）と同じ置き方。PC はマニフェスト（`netgd_send.manifest.Manifest.render()` の文字列）と、ファイルごとの出どころを送る。

**`POST /api/sd/image`**

```json
{"manifest": "NETGD-MANIFEST 1\nimage 02\ntype gdi\nfile 1234 0A1B2C3D disc.gdi\n...\nend\n",
 "sources": ["http", "pc:/pc/games/crazytaxi/track01.bin", "pc:/pc/games/crazytaxi/track02.raw", "http"],
 "mode": "resume", "allow_fragmented": false}
```

- `sources`：マニフェストの `file` 行と同じ数・同じ順。`"http"`（PC が `PUT .../data` で送る）か `"pc:" + dcload のパス`（`/pc/` で始まる。DC が開いて読む）。省略 = 全部 `http`。単体起動、または `pc_sources: false` で `pc:` があれば `409 no_dcload`。
- `mode`：`new`（フォルダが無いか空）／`resume`（既定：`NETGD.MF` が同じなら `NETGD.CKP` から続け、もう完成していれば何もしない。違うものがあれば `409 exists`）／`overwrite`（中身を消してから。ただし消すファイルが 64 を超えるフォルダは `409 exists`（`files` に数）：先に `DELETE ...?recursive=1`（G8 の A が要る）で消す）。
- 検査：マニフェスト（`422 bad_manifest`）、フォルダのガード（§9、`force` は無い）、空き（必要量 + 16 MiB、`507 no_space`）。
- 型 `cue`（R230、Redump の cue/bin）：記述子は `disc.cue`（8.3）、`.bin` は cue の `FILE` の名前のまま（ファームは 8.3 → 長い名前の順で探す）。`.cue` は `DISC.NGP` で書き、確定で `DISC.CUE`。ほかの `.gdi`／`.cdi`／`.cue`／`.ngp` と、FAT の短い別名の形の名前（`TRACK0~1.BIN`）は `422 bad_manifest`。
- DC：フォルダ作成 → `NETGD.MF` → `NETGD.CKP`（確保中）→ 全ファイルを連続確保（`ngfs_alloc_file`。取れなければ `409 fragmented`、`allow_fragmented` なら断片化で続ける）、記述子は `.NGP` → `NETGD.CKP`（転送中）。確保は FAT を読むので数十秒かかることがある（PC の待ちは 180 秒）。
- 応答：新規 `201`、再開・完成済み `200`。本体はジョブの状態（下）。同時に持つイメージのジョブは 1 つ（終わっていないジョブがあれば `409 busy`）。

イメージのジョブの状態（`GET /api/jobs/{id}`、`kind: "image"`）：

```json
{"job": "j1", "kind": "image", "state": "transfer", "folder": "/02",
 "resumed": false, "fragmented": false, "next": 1,
 "files": [{"index": 0, "name": "disc.gdi", "size": 92, "crc32": "0A1B2C3D", "src": "http", "have": 92, "done": true},
           {"index": 1, "name": "track01.bin", "size": 1234567, "crc32": "...", "src": "pc", "have": 0, "done": false}],
 "progress": {"done": 92, "total": 1234659}, "error": null, "result": null}
```

| `state` | 意味 | 次に PC がすること |
|---------|------|-------------------|
| `transfer` | `next` のファイルのデータを待っている | `src` が `http` → `PUT .../data`、`pc` → `POST .../pull` |
| `pulling` | DC が `/pc/` から読んでいる | `GET /api/jobs/{id}` を待つ |
| `written` | 全ファイル書き終えた | `POST .../commit` |
| `verifying` | 確定の前の検証中 | 待つ |
| `complete` | 確定した（`.GDI`/`.CDI` になった） | 終わり。`result = {"folder","files","bytes","verified"}` |
| `stopped` | 中止・`/pc/` の読み失敗・`lost`（`error` を見る） | 同じ `POST /api/sd/image`（`mode: "resume"`）でやり直す |
| `failed` | 検証で不一致など | `error` を見る。`overwrite` でやり直す |

- **ファイルはマニフェストの順に 1 つずつ**書く（`NETGD.CKP` が「先頭から書き終えた数 + いまのファイルの位置」しか持たないため）。`next` が今のファイル。
- `have`：再開のとき、書き終えたファイルは `size`、今のファイルは `NETGD.CKP` の位置（8 MiB の倍数）、残りは 0。

**`PUT /api/sd/image/{id}/data?index=I&offset=N`**、本体 = 範囲（最大 1 MiB）、`X-CRC32` 必須。

- `I == next` かつ `N == have` でなければ `409 offset_mismatch {"index": next, "have": have}`。範囲は 512 の倍数（ファイルの最後だけ端数可）。
- `422 crc_mismatch`：何も書かない。送り直す。
- 8 MiB ごとに `NETGD.CKP`。ファイルの最後で、受け取りながら計算した CRC をマニフェストと比べる。違えば `422 file_crc_mismatch`、そのファイルの `have` は 0 に戻る（先頭から送り直す）。
- `200 {ジョブの状態}`。

**`POST /api/sd/image/{id}/pull`**：`next` のファイルの `src` が `pc` のとき。`202 {"pending": "job", "job": id, "state": "pulling"}`。DC は `pc` のファイルを順に（256 KiB ずつ、netgd-recv と同じ読み方）、`http` のファイルか最後に来るまで読む。終われば `transfer` か `written`。`/pc/` の読み失敗 → `stopped`（`error: src_io`）。`next` が `http` → `409 job_state`。

**`POST /api/sd/image/{id}/commit`**、本体（任意）`{"verify": true}`：`written` のとき。`202`、`verifying` → `complete`。`verify: true`（既定）なら各ファイルをファームの VERIFY（連続でなければ G1 読み）でマニフェストの CRC と比べ、最後に INFO の拒否数が増えていないことを確かめる。不一致 → `failed`（`verify_mismatch`）。確定：`NETGD.CKP` 完了 → `.NGP` の拡張子 3 バイトを書き換え → `NETGD.CKP` を消す → `f_sync`。

**`DELETE /api/jobs/{id}`**：中止（`stopped`）。SD はそのまま（再開できる）。

## 12. セッション全体の流れ（例）

```
PC                                         DC (netgd-mgr)
GET  /api/info                       ->    session.state = idle
GET  /api/sd/ls?path=/&classify=1    ->    ARM (E0 10, 600 s), fast mount, 200
POST /api/sd/image {manifest...}     ->    folder, NETGD.MF/.CKP, contiguous alloc, 201 job j1 (next=0, http)
PUT  /api/sd/image/j1/data?index=0&offset=0  (disc.gdi)          -> 200 next=1 (pc)
POST /api/sd/image/j1/pull           ->    202; DC reads /pc/... 256 KiB at a time
GET  /api/jobs/j1  (poll)            ->    pulling ... transfer next=3 (http)
PUT  /api/sd/image/j1/data?index=3&offset=0  (name.txt)          -> 200 written
POST /api/sd/image/j1/commit         ->    202; VERIFY, commit .NGP -> .GDI
GET  /api/jobs/j1  (poll)            ->    complete
POST /api/session/end                ->    DISARM, "reset the Dreamcast", reset_required = true
```

ARM を失ったとき：SD の要求が `409 rearm_needed` → PC は `POST /api/session/arm` → 同じ `POST /api/sd/image`（`resume`）で続ける。`tools/netgd` の `send_image` はこれを 1 回だけ自動で行う。

## 13. DC 側の実装メモ（`tools/netgd-mgr`）

- 土台：セーブマネージャの `httpd.c`（keep-alive を足した）、netgd-recv の `ngfs.c`・`fwctl.c`・`manifest.c`・`crc32.c`、網の立ち上げは netgd-menu の `nm_net`（`net_kos.c`・`nm_netup.c`）。
- 網（2026-12-04 実機で直した）：セーブマネージャ `net.c` の上げ方（`net_init` のあと `fs_dclsocket_init`）は dcload の下で `fs_dclsocket_init()` が PC の ARP で回り続け、画面が「bringing up the BBA ...」のまま 80 番が開かなかった。いまは `nm_net_up`：`eth_init()` 1 回、全 netif に IP（DHCP を聞かせない）、`net_init(0)` を別スレッドで 30 秒まで、PC の ARP を 8 秒まで、`fs_dclsocket` は終了時の DC00（dc-tool-ip に戻す）のためだけ。各段階を画面の下 3 行に出す。`net_init` が失敗したら二度目は呼ばない（KOS 2.3 の assert）。受付は `bind` の前に `SO_RCVBUF` 20 KiB。
- 受信：ヘッダ 4 KiB まで。本体は `recv()` 16 KiB ずつ RAM（最大 1 MiB + 128 KiB）へ。**CRC を確かめてから書く**。本体を全部 RAM に受けてから処理するので、`g_sd`／`g_st` を持ったままソケットを待つことは無い。
- ソケット（KOS、2026-12-04 実機の固まりのあと）：受付も接続も非ブロッキング、待ちは `recv`／`send` + `thd_sleep(1)`（netgd-menu の `nm_net` と同じ）。**KOS の `poll()` は使わない**：KOS 2.3 の `poll()` は自分の一覧の mutex を持ったままソケットの mutex を取り、BBA の受信スレッド（優先度 1）はソケットの mutex を持ったまま `__poll_event_trigger` で同じ一覧の mutex を取るので、両方が待ち合って受信が止まる（ping も返らない）。
- 画面の文字：BIOS のフォント（G1 バスの ROM）は起動時に RAM へ写し、以後の描画は RAM から（画面スレッドが処理スレッドの G1 の PIO・ファームのコマンドの最中に ROM を読まない。e9eaaac8 のバス保護の解除とも重ならない）。
- 心拍（画面 15 行目、ネットワークが上がったあと）：`U12d A34a W56w H12k 34i 56i 78i r123 456K t789` = 画面 U（d 描画・p パッド・v VMU・s 休み）、受付 A、作業 W（w 待ち・l `g_st`・a 許可・j 作業・k INFO）、処理スレッド H（i 空き・h ヘッダ・b 本体・r 処理・s 送信・k keep-alive 待ち）の 2 桁の心拍と今の段階、答えた要求の数、受けた KiB、起動からの秒。優先度 9 の別スレッドが鍵を取らずに 0.5 秒ごとに描く。止まった数字が固まったスレッド。行ごと止まれば何も動いていない（優先度 1 の受信スレッドの空回り・割り込み禁止・バスの停止）。
- 送信：16 KiB ずつ。範囲の GET は読みながら送る（CRC はヘッダに要るので、範囲を先に読んで RAM で計算してから送る）。
- 作業スレッド：引き取り・検証・確定・INFO の keepalive。HTTP スレッドとは状態を鍵で分ける。作業中の SD の変更要求は `409 busy`。
- `/pc/` の読み：netgd-recv R217 と同じ `open`/`read` で 256 KiB。dc-tool-ip の `-x` で起動され、`pc_sources: true` のときだけ。KOS 版は KOS の網が BBA を持つので **使わない**（dcload のシステムコールが同じ BBA に触る。`fs_dclsocket` の `/pc/` は未試験）。PC 側のテスト用サーバ（`netgd-mgr-host --mode dcload`）だけが `true`（`--no-pc-sources` で `false`）。
- 画面：IP、モード、セッションの状態（ARM の残り秒）、最後の要求、許可の確認（A／B）、「Dreamcast をリセットしてください」。START で「この起動中は全部許可」。
- VMU と起動（2026-12-05 の実機：答えない VMU を A2 に挿すと黒い画面のまま起動しない）：KOS 2.3 は `main()` の前に maple の最初の探索を無期限に待ち、拡張ソケットの機器がデバイス情報に答えないとそのポートを完了にしない。KOS 版は待ちを 2 秒までにする。VMU の抜き差しを見るのは作業スレッド（0.5 秒ごと、`vmu` イベントと画面 18 行目の `VMU: A1 B1! (!=bad)`）で、画面のスレッドは VMU の鍵を取らない。読めない VMU は `present: true, readable: false`（1 ブロック 3 回で諦める）、中身は `503 vmu_unreadable`。maple に答えない機器は KOS が認識しないので `present: false`。
- 画面の幅（2026-12-05 の実機：55 文字の行の終わりが切れた）：文字は BIOS フォント 12×24、行は x = 16 から **50 文字**（616 px まで。640 px に入る）。どの行も 50 文字以下にする：決まった文は 50 文字以下で書き、長さが決まらないもの（許可の `prompt`、状態の 1 行、G1 の診断）は `mgr_ui_wrap` が空白で折るか、入りきらない分を `..` で切る（切れた分は dcload のログに全文）。ホスト版は 50 文字を超える描画を数え（`/api/test/screen` の `overflow`）、テストが 0 を確かめる。心拍の行は 50 文字に収めるため要求数と秒を下 4 桁にする。
- 終わりの画面（2026-12-05、R219 の実機で 1 行の案内に気づかなかった）：**この起動で SD に 1 回でも書いた後**（`reset_required`）、`POST /api/session/end` の後と、セッションを失ったとき、画面全体を赤にして大きな文字（BIOS フォントの 3 倍）で「RESET THE / DREAMCAST NOW」、2 倍の「Dreamcast をリセットしてください」（BIOS フォントのかな・カナ、起動時に RAM へ写す）、下に理由・手順・持ち主の PC・最後の E0 の失敗。PC がまた ARM するまで（またはリセットまで）出し続ける。許可待ち（VMU の書き込み）があるときだけ普通の画面に戻して A／B を出す。心拍の行（15 行目）はそのまま。何も書かずに終えたとき（§5.3）は赤くせず、普通の画面の 5 行目に `SD session closed (nothing written, no reset)`。
- テスト：PC 上で `tools/netgd/tests/fake_dc.py` と同じ応答になるか、`tools/netgd` のテストを実機に向けて確かめる（`NETGD_HOST`）。

## 14. PC 側（`tools/netgd`）

使い方は `tools/netgd/README_ja.md`。MCP・GUI が呼ぶ公開 API：

```python
from netgd.client import NetgdClient, NetgdError   # + 型付きの例外（client.py の ERRORS）
c = NetgdClient(host="192.168.10.2", port=80, timeout=30.0, retries=3, range_bytes=262144, put_bytes=16384, keep_alive=True,
                put_inflight=None)   # R238: None = limits.put_inflight (§3.6)
c.close()   # このスレッドの keep-alive の接続を閉じる
c.info(); c.ping()
c.session_arm(); c.session_end(abort=False, exit=False)
c.ls(path, classify=False); c.stat(path); c.statfs(exact=False); c.probe(path)
c.read_file(path, out, offset=0, length=None, progress=None); c.get_file(path, local, progress=None)
c.write_file(path, src, size, overwrite=False, force=False, progress=None, on_approval=None); c.put_file(local, path, ...)
c.mkdir(path, parents=False); c.rename(src, dst, overwrite=False, force=False, on_approval=None)
c.delete(path, recursive=False, force=False, on_approval=None); c.verify(path, crc32=None, progress=None)
c.selftag(path, remove=False, on_approval=None)   # §9.3
c.job(id); c.wait_job(id, progress=None, timeout=None); c.cancel_job(id)
c.approval(id); c.wait_approval(id, timeout=None, on_approval=None); c.events(since=None, timeout=25)
c.image_begin(manifest_text, sources=None, mode="resume", allow_fragmented=False)
c.image_put(job, index, offset, data); c.image_pull(job); c.image_commit(job, verify=True)
c.vmu_slots(); c.vmu_list(slot); c.vmu_image(slot); c.vmu_file(slot, name, fmt="dci"); c.vmu_check(slot)
c.vmu_put_image(slot, data, etag, on_approval=None); c.vmu_put_file(slot, name, data, etag, fmt="dci", overwrite=False, on_approval=None)
c.vmu_delete(slot, name, etag, on_approval=None); c.vmu_copy(slot, to, etag, names=None, on_approval=None)

from netgd import ops, vmu, launch
ops.plan_image(image, slot=None, name=None, title=None, art=None)
ops.choose_slot(client, plan)
ops.send_image(client, image, slot="auto", name=None, title=None, art=None, mode="resume", via="auto",
               allow_fragmented=False, verify=True, pc_drive=None, progress=None, log=None)
ops.get(client, remote, local, progress=None); ops.put(client, local, remote, overwrite=False, force=False, progress=None)
vmu.list_slots(client); vmu.list_files(client, slot); vmu.pull(client, slot, name=None, out=None, fmt="dci")
vmu.backup(client, slots=None, root=None); vmu.restore(client, slot, image_path, root=None, on_approval=None)
vmu.push_file(client, slot, path, overwrite=False, root=None, on_approval=None); vmu.remove(client, slot, name, root=None, on_approval=None)
launch.find_dc_tool_ip(); launch.find_mgr_elf(); launch.find_mgr_cdi(); launch.probe(host); launch.start(host, elf=None, dc_tool=None, wait_s=20)
ops.install_mgr(client, cdi, slot="auto", name=None, on_approval=None, progress=None, log=None)   # §9.3: 送信 + selftag
vmu.copy(client, slot, to, names=None, root=None, on_approval=None)
```

進み具合のコールバック：`read_file`／`write_file`／`get_file`／`put_file`／`ops.get`／`ops.put` は `progress(done, total)`、`ops.send_image` は `progress(done, total, file_name_or_None)`、`wait_job`／`verify` は `progress(job_json)`。

`on_approval(info)` は許可待ちになったときに 1 回呼ばれる（`info` は §7.1 の `202` の本体。GUI は「Dreamcast で A を押してください」を出す）。

## 15. 未確認・心配な点

- 単体起動のとき netgd-mgr 自身のフォルダ（G5）はファームからは分からない（2026-12-05：目印 `NETGD-MGR.TAG` で守るようにした。§9.2。PC から入れたフォルダには `netgd install-mgr`（§9.3）で目印を付ける。目印を置き忘れると以下のとおり）：b4 にはマウント中のフォルダを答えるコマンドが無く、`GDEMU.ini`／`GDEMU.CFG` の既定は「電源を入れたときのイメージ」（たいてい GDmenu の `01`）で、GDmenu から選んだ netgd-mgr のフォルダではない。netgd-mgr は全部 RAM に読み込まれて動く（GD-ROM を読まない）ので、自分のフォルダを消されても動き続けるが、カードからは無くなる。PC 側で消す前に確かめること。
- LAN につないだとき（直結でないとき）：最初に要求した機械が持ち主になる（§3.1）。それより前に別の機械が先に取ると、正しい PC は `403` になる（DC の画面の `PC:` で分かる。X を 2 秒押して外す）。持ち主の PC からは認証なしで全部できる（D1）。dcload の下では `pc:` の取り込みで **PC のファイルを SD に写せる**ので、持ち主の PC 以外から届かないことが前提。
- 応答の送信（KOS の `send()`）には時間切れが無い（送る前に書けるようになるのを 15 秒待つだけ）。読まない相手が処理スレッドを塞ぐ余地は残る。

- KOS の TCP で 16 KiB の PUT を keep-alive で続けたときの速さ（期待：書き込み込みで 500 KiB/s 以上。2026-12-04 の 256 KiB の範囲は 4.7 KiB/s、16 KiB を 1 要求 1 接続では 30 秒の時間切れのあと DC ごと固まった：KOS の `poll()` の待ち合い（§13）が有力）。
- ファームから「いまマウント中のフォルダ」を読む手段（§9.2 の (1)）は b4 に無いかもしれない。無ければ `GDEMU.ini`／`GDEMU.CFG` の既定だけ。
- dcload の下での `nm_net` の立ち上げと、`exit: true` での dc-tool-ip への戻り（`fs_dclsocket` の DC00）。`pc:` をまた使うなら、`fs_dclsocket` の `/pc/`（KOS の UDP の上）で 256 KiB を読めるかを先に実機で確かめる。
- 600 秒の ARM と 30 秒の INFO で、ファームの無通信タイムアウトが本当に延びるか（`left_s` を実機で見る）。
