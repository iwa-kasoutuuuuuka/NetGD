# B8：BBA 経由のファーム更新（GDEMU 6.0 の b4、設計 A）― 設計・実装・実機試験の計画

2026-12-04、Opus。ブランチ `build/netgd-b4`。**ホスト試験とビルドまで。実機・probe-rs・SD カード（E:）・書き込みは一切していない。**
親：`docs/research/ag16k-b7-resident-plan.md`（R211：常駐部、`NETGD.OGF` の自動更新）。LOG R212。

根拠の印：**[コード]** リポジトリを読んで確認／**[試験]** ホスト試験で確認／**[測定]** 今回測った／**[推測]**。

---

## 0. 要約

1. Dreamcast で dcload-ip から走らせるプログラム `tools/netgd-ogfput` が PC の `/pc/…/NETGD.OGF` を読み、
   **SD に前もって置いた同じ大きさの `NETGD.OGF` の中のセクタだけ**を b4 に書かせる。FAT・ディレクトリ・MBR は書かない。
   書き終わって検証が通ったら画面で A / START を長押し → APPLY → b4 が R211 の要求（GPBR0＋リセット）→ 常駐部が書き込む。
2. **「ファイルの後ろに詰め物」は今の常駐部が断る**ので使わない（§2-1）。代わりに**イメージの中を詰める**（`fwimage.py fill` / `build --fill`）：
   アプリの後ろ・末尾 CRC の前を 0xFF で埋め、記述子と CRC を付け直す。6.0 では常に 512 + 0x1BE00 = **114,688 B**。常駐部は変えない。
3. 純粋ロジックは `psload::b8ogf`（命令の解読、範囲の検査、セクタ → LBA、ヘッダを最後に書く状態遷移、APPLY の判定）。試験 14 件（電源断の総当たりを含む）。
4. b4 側は `mcu/netgd/src/b4_ogf.rs`（`0xE0` の副命令 6 つ）。`NETGD_B4_OGFW=0` か `resident` なしでは今までどおり `0xE0` は未知の命令。
   イメージは **91,136 → 97,280 B**（使用 90,692 → 97,156 B、+6.5 KB。目標の 2 KB は超えた、§5）。
5. Dreamcast 側は KOS のプログラム。ホスト試験は模擬ドライブで 4,962 項目（電源断は書き込みごと、まるごと・途中まで）。DreamSDK でビルドできる。

---

## 1. 決定（ユーザー、2026-12-04、設計 A）

| # | 決定 |
|---|------|
| 1 | SD に**前もって用意した** `NETGD.OGF` をその場で上書きする。MCU は FAT・ディレクトリ・MBR に書かない。書くのは起動時の検査が割り出したファイルの範囲（エクステント）の中のセクタだけ。ファイルは PC で 1 回作る |
| 2 | 運び方：dcload-ip で走る Dreamcast のプログラムが `/pc/NETGD.OGF`（dcload のファイルサービス、実機確認済み）を RAM に読む |
| 3 | 書き込みと検証の後、Dreamcast の画面で確認（A / START）→ APPLY：b4 がファイルを検査し直して既存の GPBR0 の要求＋リセット。常駐部が書く |
| 4 | 書く順：まずヘッダのセクタを無効に、1..n を書き、全部読み直してペイロードの CRC を確かめ、最後に本物のヘッダ。SD は 24 MHz 以下（既存のクロック）、CMD24 の 1 ブロックごとに読み直して比較。命令は `0xE0` IMAGE_CTL の番号のベンダー命令、b4 だけ、既存の版の確認（`52 00` / OGDM）で NetGD でないドライブには送らない。セカンダリ（G2）は対象外 |

## 2. 調べたこと

### 2-1 詰め物のあるファイルを誰が受け付けるか [コード][試験]

- **b4 の起動時の検査**（`b4_card.rs` `ogf_check`）：`e.size >= 1024`、ヘッダの `len` から最後の語の位置を出し `off + 4 <= e.size` を見るだけ。
  ファイルがイメージより長くても受け付ける。
- **常駐部**（`bootcore::update::validate`）：ファイルの終わりまで「ヘッダ → ペイロード」を繰り返し読む。最後のイメージの後ろの 512 B は
  次のヘッダとして `parse_header` に渡り、0xFF でも 0x00 でも `BadHeader`（結果 5）。**何も消さずに断る。**
  試験 `mcu/bootcore/tests/layout16k.rs` `padding_after_the_image_is_refused`。
- 常駐部を変えれば詰め物も通せるが、常駐部は SWD でしか書き直せない。そこで**イメージの中を詰める**：記述子の長さ・末尾 CRC・ヘッダの長さと CRC を
  付け直すだけで、常駐部・b4 の検査・`app_differs` はそのまま通る（試験 `a_filled_image_is_installed`）。上限は `APP_MAX_LEN` = 0x1BE00 なので
  **詰めたファイルはいつも 114,688 B**、次の版もそのまま上書きできる。代わりに更新のたびに 114 KB 全部を書く（91 KB との差は数秒以内［推測］）。
- 詰めたイメージの 0xFF の部分もフラッシュに書かれる（EWP で 0xFF）。記録ページ 0x9FF00・予備 0x9FE00 は範囲外のまま（`APP_END` = 0x9FE00）。

### 2-2 プライマリの data-out [コード]

- プライマリ（GD-ROM）の書き込み FIFO は **32 語**（`fpga/amaranth/hw/ide_device.py` `WRITE_FIFO_DEPTH`）。b4 の `data_out`（SET_MODE）は
  全部が FIFO に入るのを待ってから取り出し、`run6::pop_ok` は 6 語（パケット 1 個）までしか許さない。512 B（256 語）はそのままでは入らない。
- スロット 19 bit 2（PIO 書き込みのフロー制御）を入れると、FIFO に空きがある間だけホストに DRQ を見せ、256 語目で BSY を立てる（同じファイル、
  セカンダリの WRITE SECTORS のために入ったもの）。**WRITE はこれを使い、1 つの DRQ ブロック 512 B を、ホストが書く間に取り出す**。
  ホスト（netgd-ogfput の `ata_kos.c`）は 1 語ごとに Alt Status の DRQ を見てから書く。
  小さいブロックを何度も DRQ で出す方法は、ホストが「前のブロックの DRQ がまだ立っている」のを次のブロックと取り違える（BSY を MCU が立てるまでの隙間）ので採らない。
- **プライマリで書き込みフロー制御を使うのは初めて**（実機未確認）。v55r の中核が amaranth のこの版と同じかは、ビットストリームの由来からの推測。

### 2-3 SD の書き込み [コード]

- `embassy_atsam3::hsmci::write_block`（CMD24、送る前と書いた後に NOTBUSY を待つ）がある。b4 の読みは `hsmci::read_block` なので同じ層で書く。
  High-Speed は使っていない（`HS_CLOCK_HZ` = 0）ので、書きも b4 のクロック（`SD_HZ`、既定 24 MHz、`NETGD_B7_SD_HZ=12` で 12 MHz）。
- 書いた直後に同じセクタを CMD17 で読み、512 B を比べる（`b4_card.rs` `ogfw_write`）。

## 3. 設計

### 3-1 命令（`0xE0`、プライマリへの ATAPI パケット、`psload::b8ogf`）

| CDB | 名前 | データ | 内容 |
|-----|------|--------|------|
| `E0 03` | VERSION | in 32 B | `"OGDM"`、プロトコル 3、機能 `0x10`（BBA 更新）、6..7 常駐部の世代・フラグ、8..31 文字列 `netgd-b4 ogfw`。本体ファーム（`ide.rs`）と同じ形 |
| `E0 0A` | INFO | in 32 B | `"NGOF"`、1、状態、理由、フラグ（bit0 割り出し済み、bit1 X6 で要求できる、bit2 カードあり）、ファイルの大きさ、書いた数、検証した CRC、今のアプリの長さ・末尾語、エクステント数 |
| `E0 0B "NGOF"` | OPEN | なし | カードとファイルが起動時と同じか（MBR の区画の先頭、ブートセクタのボリューム番号、FAT の配置、ファイルの先頭クラスタと大きさ） |
| `E0 0C "NGOF" idx` | WRITE | out 512 B | ファイルのセクタ `idx`（u32 LE、CDB 6..9）。範囲内の LBA だけ CMD24 → CMD17 で比較 |
| `E0 0D "NGOF" crc` | VERIFY | なし | カードから 1..n-1 を読み直し、CRC-32 がツールの値と同じか |
| `E0 0E "NGOF" crc` | APPLY | なし | カードのファイルを検査し直す（§3-4）。GOOD を返して 200 ms 後に要求＋リセット |

- 断るときはすべて CHECK 5/24/00。理由は INFO の byte 6（`b8ogf::Why`：1 未割り出し … 17 カードなし）。
- 鍵 `"NGOF"` の無い OPEN / WRITE / VERIFY / APPLY、知らない副命令は CHECK（迷い込んだ `0xE0` でカードに書かない）。
- `0xE0` は b4 のどの表よりも先に答える（ボタンの窓・D7 の規則も通らない）。
- ツールはまず `52 00` を送り、ファームの語が NetGD の 5.20.0 のときだけ `E0 03`。純正 GDEMU には `E0` を送らない（netgd-recv の `fw_probe_netgd` と同じ規則）。
  `OGDM` でも機能 `0x10` が無ければ（本体ファーム、`NETGD_B4_OGFW=0` の b4）何も書かない。

### 3-2 書いてよい範囲（`b8ogf::map_ok`、`lba_of`、`lba_in_file`）

- 起動時の `ogf_check` が `NETGD.OGF` を見つけ、エクステント（最大 16）に割り出せたときだけ地図を残す（ヘッダが無効でも残す：途中で切れた更新を終わらせるため）。
- 地図の条件：大きさは 1,024 B 以上・512 の倍数・512 + 0x1BE00 以下、エクステントは 1〜16 個でファイルを覆う、どれもデータ領域の中（区画の先頭より前・予約領域・FAT には無い）でクラスタの境目から、
  ルートディレクトリの最初のクラスタと重ならない、互いに重ならない。満たさなければ割り出さなかったのと同じ。
- 書く LBA は `Sess::write` が `lba_of` で出し、`lba_in_file` でもう一度確かめる。最後のクラスタのうちファイルの外のセクタも書かない。

### 3-3 状態遷移（`b8ogf::Sess`）

```
Idle --OPEN--> Open --W0(ヘッダでない)--> Inval --Wk(k>=1)--> Inval --VERIFY 一致--> Verified --W0(本物のヘッダ)--> Committed
                                           ^  VERIFY 不一致 ----'      |  Wk(k>=1) ------------> Inval
どこでも：書き込み・読み直しの失敗、カードなし --> Failed（OPEN からやり直し）
```

- 本物のヘッダ（"OGFW" で始まる）は Verified のときだけ、しかも `len + 512` がファイルの大きさ、ペイロード CRC が検証した値、bootcore の
  `parse_header`＋`check_header`（2E、16 KB 配置、種類 0）が通るときだけ。Open / Committed でヘッダを書くには、まず無効にする。
- 電源断：どの時点でもカードのファイルは「元のまま」「ヘッダが無効（b4 も常駐部も入れない）」「新しいものが完全」のどれか
  （試験 `psload/tests/b8ogf.rs` `power_cut_at_every_write`、`netgd-ogfput` `test_power_cuts`：書き込みのたび、まるごとと途中まで）。

### 3-4 APPLY（`b8ogf::apply_verdict`、`b4_ogf.rs` `on_card`、`b4.rs` `ogfw_apply_reset`）

- Idle か Committed のときだけ（書いている途中は Busy）。カードからヘッダと最後のセクタを読み、`app_differs`（このボードのアプリのヘッダで、今のアプリと違う）、
  `len + 512 == 大きさ`（常駐部は後ろのバイトを断るため）、ヘッダの CRC がツールの値、カードから計算したペイロード CRC がヘッダの値、
  b4 の覚え書き（0x9FE00、R211 F3）がこのファイルを指していない、規則 X6 が許す。
- 通れば GOOD を返し、ホストが読む間 200 ms 待ってから：R14 を放す → バス・FPGA を止める（`fpga_off`）→ SD の線を戻す → **GPBR4 = `B4SP`**
  （`B4RN` のままだと次の起動が逃げ道になる）→ `resident::request_recovery()`。
- X6 で断られたとき（この起動が要求への答えのとき）は電源を入れ直せばよい：起動時の検査が違う `NETGD.OGF` を見つけて同じ要求をする。

### 3-5 ログ

`PF b4 ogfw map …`（起動時）、`PF b4 ogfw k= sub= why= st=`（命令ごと、WRITE は idx 0 と失敗だけ）、`PF b4 ogfw write …`、`PF b4 ogfw verify want= card=`、
`PF b4 ogfw apply want= len= card= memo=`、`PF b4 ogfw apply: … (reset)`。

## 4. 実装（コミット）

| コミット | 内容 |
|----------|------|
| 74dc5471 | `psload::b4::Btn`：押したままのボタンは `BTN_SAMPLES` 回続けて離れて見えるまで待つ（T6 の Sonnet の細目） |
| f278afc2 | P0：`fwimage.py fill` / `build --fill`、bootcore の試験（詰めたイメージは入る、後ろの詰め物は断られる） |
| f695fb60 | P1：`psload::b8ogf` と試験 |
| 01c2950a | P2：b4 の `0xE0`（`b4_ogf.rs`、`b4_card.rs` の地図と書き込み、`b4.rs` の `OGFW`・`ogfw_apply_reset`、`b4_srv.rs` の `complete` 分離） |
| 94ba03ed | P3：`tools/netgd-ogfput`、`fwcore` の `FW_LAYOUT_16K` |
| （この次） | 文書（この計画書、LOG R212）、ci-local |

`b4_srv.rs` の変更は `xchg` の完了部分を `complete()` に出したこと（中身は同じ）と `data_in` を `#[inline(never)]` にしたことだけ。
`NETGD_B4_OGFW=0` のビルドは 90,624 B（元の 91,136 B より小さい）。

## 5. 大きさ [測定]

`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4,resident`：

| | イメージ（`.image_crc` の終わり） | 使用（`.image_pad` まで＋4） |
|--|--:|--:|
| 前（f695fb60 の b4 は 74dc5471 と同じ） | 91,136 | 90,692 |
| 後（既定、`OGFW` あり） | 97,280 | 97,156 |
| 後（`NETGD_B4_OGFW=0`） | 90,624 | 90,436 |

増分 +6.5 KB の内訳（`nm`）：`ogf::serve` 2.9 KB（defmt の呼び出し、データの入出力、各命令）、`fat::probe` は使わない形にした、`map_ok` 410、
`ogfw_write`（CMD24 の取り込み）422、`on_card` 422、`Sess::write` 294、`card_crc` 246、`complete` 346（`xchg` は −570）、`run` +500。
アプリ領域 114,176 B に対し残り約 16.9 KB。**目標の 2 KB には届かない。** 削るなら：ログを減らす、`ogf_check` と `on_card` の共通化、`map_ok` を起動時だけに。

## 6. ホスト試験 [試験]

| 対象 | 件数 | 主な中身 |
|------|-----:|---------|
| `common/psload` | 350（+15） | `b8ogf` 14：解読、地図の規則、セクタの対応、状態遷移、APPLY、電源断と読み直し不良のカード模型、`pop_stream_ok`。`Btn` の跳ね返り 1 |
| `mcu/bootcore` | 145 / `--features layout-16k` 146（`layout16k` +2） | 詰めたイメージは入る、後ろの詰め物は断られる（何も消さない） |
| `tools/fwimage` | 66（+4、3 skip） | `fill` の付け直し・大きさ・断る場合・CLI |
| `tools/netgd-ogfput` | 4,962 項目 | 純正・本体ファーム・無応答を断る（純正に `E0` 0 個）、ファイルの検査、通しの更新、ドライブ側の拒否（未割り出し・差し替え・読み直し不良・黙った破損・X6・覚え書き・同じ版・別 CRC）、電源断 3 種 × 全書き込み、確認の操作 |
| `tools/netgd-fwupd` | 1,001 項目 | `fwcore` の変更後も 8 KB の既定は同じ（`FWUPD_GOLDEN_DIR` は Windows の道で渡す必要あり：msys の `/tmp` は gcc に見えない） |

## 7. 実機試験の計画 P4（ユーザーの作業。書き込みごとに OK をもらう）

前提：今の実機は常駐部 resident-dev3 ＋ b7v10（R211）。新しい b4（OGFW あり）を一度 SD の `NETGD.OGF` で入れる（R211 の自動更新、SWD 不要）。

| 段 | カード | 内容 | 合格 |
|----|--------|------|------|
| P4-0 | 普段のカード | 新しい b4 を**詰めた** `NETGD.OGF`（114,688 B）で入れる（PC でコピー → 電源投入）。GDmenu とゲームが今までどおり | GPBR1 0x4EB10601 → 次は 0x4EB10000、RTT に `PF b4 ogfw map … ok=true` |
| P4-1 | **捨ててよいカード** | INFO だけ：`make OGF_PATH=/pc/nonexistent` で作ったものを走らせ、「Cannot open」で止まるまで。画面の Drive / Card 行と RTT の `PF b4 ogfw k=… sub=0x03` / `sub=0x0a` を見る | 書き込み 0、`52 00` → `E0 03` → `E0 0A` の順 |
| P4-2 | 捨ててよいカード | 中身の違う詰めたファイル（`NETGD_BUILD_TAG` だけ違う版）を書いて **B**。PC でカードの `NETGD.OGF` が新しいファイルとバイト一致、カードの他のファイル・FAT がそのまま（`fsck` / `chkdsk`、前後のイメージの比較） | 一致、FAT・ディレクトリに差なし |
| P4-3 | 普段のカード | 同じく書いて **A 長押し** → 再起動 → 新しい版が INFO に答える | 画面「Installed」、GPBR1 0x4EB10601、0x84000〜 が新しい版と一致 |
| P4-4 | 捨ててよいカード | 書いている途中で**電源を切る**（進捗が半分くらい）。入れ直すと古い b4 のまま普通に動く（ヘッダが無効なので頼まない）。もう一度走らせると最後まで進む | 古い版で起動、2 回目で完了 |
| P4-5 | 普段のカード | APPLY の直後（再起動中）に電源を切る → 常駐部の書き込みが途中なら次の起動で常駐部がやり直す（R211 の T5 と同じ） | 最後は新しい版 |
| P4-6 | — | 純正 GDEMU 相当の拒否は試験で確認済み。`NETGD_B4_OGFW=0` の b4 で「no BBA update」と出て書かないこと（任意） | 書き込み 0 |

見るもの：画面、dcload のコンソール（`[netgd-ogfput] …`）、RTT の `PF b4 ogfw …`、GPBR1、0x9FF00 の記録。

## 8. 未確認・残り・質問

- **実機で一度も動いていない**：プライマリでの書き込みフロー制御（スロット 19 bit 2）と 1 語ごとの DRQ、b4 からの CMD24（b4 の SD は今まで読むだけ）、
  サービス中の `request_recovery`（R211 は起動時の検査からだけ）、GPBR4 = `B4SP` での再起動、KOS の `ata_kos.c`、確認画面のパッド。
- 大きさ：+6.5 KB（目標 2 KB）。既定で入れてよいか、削るか（§5）。
- 詰めたイメージは常駐部の更新が毎回 114 KB になる（数秒長い）。将来常駐部を作り直すときに「後ろの詰め物」を許すかは別の判断。
- カード差し替えの検査はボリューム番号と配置とファイルの位置で見る。同じイメージを書き写した別のカードは見分けられない（その場合も書くのは同じ位置の同じファイル）。
- `ogf_check` は起動時に 1 回だけ地図を作る。PC でファイルを置き換えたら電源を入れ直す（OPEN が CardChanged で断る）。
