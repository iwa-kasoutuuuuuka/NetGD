# B7 項目 7：常駐部（ブートローダー）で SD から更新する ― 6.0 / SAM3U2E 向けの評価と計画

2026-12-04、Opus。**評価と計画だけ。書き込み・実機・probe-rs は一切していない。** ブランチ `build/netgd-b4`（3beb116e 時点）。
親：`docs/research/ag16k-b7-plan.md` §2.7（項目 7）。下敷き：`docs/design/fw-bootloader.md`（B-SD、D1〜D7）、
`docs/design/resident-app-contract.md`（世代 1、E1〜E9）、`tools/fwimage/FORMAT.md`（OGFW 形式 3）、LOG の R54〜R90・R199・R210。

根拠の印：**[コード]** リポジトリを読んで確認／**[測定]** 今回測った／**[推測]** 見積もり／**[不明]**。

---

## 0. 要約

1. **常駐部の設計と純粋ロジックはほぼ揃っている。無いのは「常駐部の実行ファイル」と「b4 をアプリとして動かす変更」の 2 つ。**
   `mcu/bootcore`（判断・CRC・FAT32 読み・OGFW 形式 3・SD 復旧の状態遷移・EEFC 命令の許可リスト・電源断の総当たり）は
   ホストテスト 143 件が今も全部通る [測定、今回 `cargo test --release`]。`fwimage seal / seal-resident`、`link/sam3u2e_resident.x`、
   アプリ側の `mcu/netgd/src/resident.rs`（VTOR、NGAP/NGAX、GPBR0/1、`request_recovery`）もある。
   ただし常駐部の本体（`mcu/resident`、S3）は**一度も作られていない**。`sizeprobe` は寸法を測るための模型で、実機で動いたことは無い。
2. 設計は v5.5（4E）を主に見ていたが、**2E（1 プレーン）の制約は最初から織り込み済み**：書き込みは RAM 上の 1 関数、FWS = 6、
   タイムアウトしたら RAM から `RSTC_CR` でリセット、ROM の IAP は使わない、GPNVM 系の命令は型に存在しない。
3. 6.0 で変わったこと：(a) ビットストリームは SD の `NETGD.BIT`（埋め込みなし）なので、**フラッシュはもう窮屈ではない**（b7v6 はコード約 84 KB、0x94F08 まで）。
   (b) ボタン PA20・LED PB18 が分かった（E6 の条件が満たされた）。ただし **PA20 は電源投入直後の約 40 ms、押していなくても Low に読める**（b5-9）。
   (c) 最終ページ 0x9FF00 は b4 の起動記録。**今の `bootcore` のアプリ上限（0x1E000）はこのページを含んでしまう** → 上限を下げる必要がある。
   (d) b4 は `resident` と一緒にビルドできない（`main.rs:55` の `compile_error!`）[測定、今回ビルドして確認]。
4. 提案：**常駐部 16 KB（0x80000〜0x83FFF）＋アプリ 0x84000〜0x9FDFF（114,176 B）＋予備 1 ページ＋記録ページ 0x9FF00**。
   更新は SD のルートの `NETGD.OGF`（OGFW 形式 3）。普段は **b4 がカードに違う `NETGD.OGF` を見つけたら常駐部に頼んで再起動**（＝ファイルを置いて電源を入れるだけ）、
   アプリが壊れていれば常駐部が自分で、最後の手段はボタンを押しながら電源。
5. 手間の合計は**ホスト側 4〜6 日 ＋ 実機 2〜3 回**［推測］。導入（SWD で常駐部を書く）は 1 回だけで、**ユーザーの明示の OK が要る**。

---

## 1. いまあるもの

### 1-1 コード

| もの | 場所 | 状態 |
|------|------|------|
| 純粋ロジック | `mcu/bootcore/src/{app,boot,crc,fat,fcr,flash,info,ogfw,part,update}.rs` | 完成扱い。`#![forbid(unsafe_code)]`、パニックなし。2E / 4E 両対応（`Part`） |
| ホストテスト | `mcu/bootcore/tests/{basics,contract,fat,fat_real,power_cut,resident,update}.rs` | **143 件すべて通過**（今回）。全 EWP の位置での電源断が 2 回の起動で収束、ロックビット・FLOCKE・「書き込み中は読めない」を持つフラッシュの模型 |
| 寸法の模型 | `mcu/bootcore/sizeprobe` | 7,034 B（R90）。**HSMCI のドライバと本物の起動コードは含まない**（`sd_read_block` は外部の仮関数） |
| 更新プログラム（形式 2、`0xF9`） | `mcu/fwupdater`、`mcu/netgd/src/fwupdate.rs` | `resident` のビルドからは外してある（E9）。b4 では使っていない |
| アプリ側の取り決め | `mcu/netgd/src/resident.rs` | VTOR を `pre_init` で、NGAP（+0x100）・NGAX（+0x120）、`.image_crc`、`boot_report()`（GPBR1）、`request_recovery()`（GPBR0 ＋ `RSTC_CR`）、`resident_info()` |
| リンカスクリプト | `mcu/netgd/link/sam3u2e_resident.x` | アプリを 0x82000 に。**`.b4keep`（0x20083F00）が無い**ので b4 にはそのまま使えない |
| イメージの道具 | `tools/fwimage/fwimage.py`（`build`・`seal`・`seal-resident`）、`FORMAT.md`（形式 3）、`vectors/` | Python・Rust・C の共通ベクタあり |
| b4 の記録ページ | `mcu/netgd/src/b4_flash.rs`、`psload::b4::FLASH_REC_ADDR = 0x9FF00` | アプリ自身が EEFC0 に EWP（ページ 511 だけ、RAM の関数、FWS 最大）。**取り決めの「`EEFC_FCR` を書くのは常駐部と更新プログラムだけ」に反する**（§2-6） |

### 1-2 オーナーの決定（LOG の決定表、2026-11-20）

- **D1** 復旧は SD だけ／**D2** 常駐部は FPGA を起こさない（I-B）／**D3** 導入は SWD／**D4** 常駐部が自己ロック（実機確認までは開発用でロックしない）／
  **D5** SD から書くのは「アプリが無効」「ボタン」「アプリの要求」のときだけ／**D6** ファイル名 `NETGD.OGF`・`NETGD.BIT`、LED は保留／**D7** S0〜S2 は済、S3 以降は実機の後。
- **E1〜E9** を推奨どおり採用。注意：**E1 の「巻き戻しのみ」はウォッチドッグのカウンタの巻き戻し（`WDT_CR`）のことで、ファームのロールバックではない。**
  E2 `handoff()` 1 本／E3 GPBR1 の報告と情報ブロック `"NGRS"`／E4 V3（4E だけ）／E5 `"NGAX"`／E6 6.0 のピンが分かるまでロックしない／E7 リセットは `RSTC_CR`／E8 LED は D6 と一緒に／E9 形式 2 を外す。
- 2026-11-22：6.0 の MCU はロックされていた → R194 で ERASE 済み。純正ファームは無い。GPNVM1（フラッシュから起動）は b4 が起動しているので立っている。

### 1-3 v5.5 / 4E を前提にしていた点と、6.0 / 2E で変わる点

| 項目 | 設計時（4E 中心） | 6.0 / 2E |
|------|------------------|----------|
| フラッシュ | 128 KB × 2 プレーン。プレーン 1 にビットストリーム | 128 KB × 1。**ビットストリームは SD**（フラッシュに無い） |
| 書き込み中の命令読み | 4E でもプレーン 0 を書く間は同じ問題 → 既に RAM 関数の設計 | 同じ設計がそのまま要る（逃げ道のプレーンが無い）。**タイムアウト時に戻らず RAM から `RSTC_CR`**（R89 の B5）は必須 |
| ROM の IAP | 使わない（任意の命令語を通すため） | 同じ。理由は安全性なので変えない |
| GPNVM | 4E は GPNVM2 も | 2 ビット。常駐部も更新も**一切触らない**（許可リストに無い）。ERASE ピンだけが GPNVM1 を消す |
| 常駐部の大きさ | 8 KB（2E で Cyclone II を埋め込むと空きが無かったため） | 空きは 30 KB 以上ある → **16 KB にしてよい**（§2-1） |
| アプリの上限 | `0x20000 − LAYOUT` | **記録ページ 0x9FF00 を除く**必要あり |
| ボタン・LED | PA20 / PB18（v5.5） | 同じピン。PA20 は電源投入直後に誤って Low（b5-9）。b4 は 1 s 後に読み直している（`BTN_RECHECK_MS`） |
| FPGA のビットストリームの検査（E4 / V3） | 4E のプレーン 1 | 不要（b4 が `NETGD.BIT` を長さ・cksum・CRC で検査済み） |
| アプリ | 汎用の `netgd`（ide.rs） | **b4**（ide.rs を使わない、GPBR4/5 を使う、起動の逃げ道がある） |

---

## 2. 6.0 の提案

### 2-1 フラッシュの配置

```
SAM3U2E 128 KB（EEFC0、256 B ページ、8 KB ロック領域 × 16）
0x00080000 ┬ 常駐部 16 KB（ロック領域 0・1）           見込み 8〜9 KB 使用
           │   …
0x00083FF0 │ 情報ブロック "NGRS"（16 B：版・世代・フラグ・常駐部全体の CRC）
0x00084000 ┼ アプリ（b4）                                最大 0x1BE00 = 114,176 B
           │  +0x000 ベクタ表（≤ 0x100）
           │  +0x100 記述子 "NGAP"（32 B：長さ・CRC。版 1 で凍結）
           │  +0x120 拡張 "NGAX"（32 B：min_gen ほか）
           │  +0x140 .text / .rodata / .data の初期値
           │  末尾 4 B：イメージの CRC32（512 B 境界で終わる）
           │  （b7v6 なら約 84 KB → 0x99200 前後まで。残り約 27 KB）
0x0009FE00 ┼ 予備ページ 510（消去のまま。誰も書かない）
0x0009FF00 ┼ b4 の起動・故障記録ページ 511（b4 だけが書く。更新では消さない）
0x000A0000 ┴
```

- **16 KB を勧める理由**：`sizeprobe` が HSMCI 抜きで既に 7.0 KB。本物の HSMCI のポーリング初期化（約 0.7〜1 KB）、起動コード、LED・ボタン・`handoff()` を足すと
  8 KB ぎりぎりか超える［推測］。常駐部は直すのに SWD が要る部品なので、詰め込みのための手書きの `memcpy` などで危険を増やしたくない。6.0 はフラッシュに余裕がある。
- 代償：`bootcore::app::LAYOUT`（いま 0x2000）と `APP_BASE`（0x82000 の直書き 2 か所）を 2E 用に 0x4000 / 0x84000 にし、
  `fwimage`・`vectors`・リンカスクリプト・`resident.rs` を合わせる。形式 3 のヘッダには `layout` 語があるので、8 KB 用のファイルを 16 KB の基板に書く事故は弾ける。
  4E（v5.5）は 8 KB のまま（4E の既定ビルドは 16 KB だと入らない）。→ `LAYOUT` を部品ごとの値にする。
- 8 KB のままでも成り立つ（アプリ上限 0x1DE00 = 122,368 B）。その場合は常駐部の実物を作って 7.5 KB 以下に収まることを先に確かめる。
- **どちらでも**：`APP_MAX_LEN` を「0x9FE00 − APP_BASE」に下げる（今は 0x9FF00 のページを含む）。512 B 単位のイメージは 0x9FE00 で終わるので、ページ 510 は予備として空ける。
- 2 つ目のアプリの置き場（A/B、ステージング）は**作らない**。84 KB × 2 は 114 KB に入らない。**ステージングは SD のファイルそのもの**（電源が落ちても消えない）。

### 2-2 起動の流れ

```
電源投入／リセット（GPNVM1 = 1 → 0x80000 の常駐部）
 1. クロック 12 MHz 水晶 → PLLA 96 MHz、FWS = 4。PIOA/PIOB のクロック。WDT_MR には触らない（E1）
 2. （配布用だけ）領域 0・1 のロックを GLB で確認、外れていれば SLB（D4。開発用は省く）
 3. 要求を集める
      GPBR0 = "NGRC"（アプリの要求）／反転値（前回の復旧が途中でリセットされた）
      ボタン：PA20 を 1 回読む。High なら終わり（通常の起動を遅らせない）。
              Low なら電源投入の誤 Low を避けて 1.0 s 時点で読み直し、まだ Low なら「押されている」（b4 と同じ規則）
 4. 要求が無ければアプリを検査：NGAP（版・長さ・CRC）→ ベクタ → イメージ全体の CRC（84 KB、4 ビット表で約 13 ms［推測］）
      合格 → GPBR1 に報告を書き、handoff()：ピンを戻し、WDT_CR を巻き戻し、VTOR = 0x84000、MSP、Reset へ
 5. 要求がある、またはアプリが無効 → SD 復旧
      GPBR0 を「進行中」に → HSMCI（1 ビット、ポーリング）→ FAT32 のルートの NETGD.OGF
      1 回目の読み：ヘッダ（形式 3、CHIPID = 2E、宛先 = APP_BASE、layout、長さ ≤ 上限）、ベクタ、ペイロードの CRC。どれか違えば 1 ページも消さない
      同じイメージ（長さ・トレーラ CRC が一致）なら書かない
      書く：先頭 2 ページを最初に消す → 残りを EWP → 先頭 2 ページを最後に書く → フラッシュ上で CRC を再検査
      成功 → そのまま handoff()（リセットしない、E2）。失敗 → LED の回数。アプリが有効ならそれへ、無ければカードを 1 s ごとに見直す
      1 回の起動で書き直すのは 3 回まで
```

- **時間**：通常の起動で増えるのは「クロック ＋ CRC」で 20〜30 ms［推測］。b4 自身の起動（カード、`NETGD.BIT` の PS）に比べれば小さい。
  ただし PA20 の誤 Low が毎回の電源投入で起きるなら、常駐部でも 1 s の読み直しが毎回走る → **実機で PA20 の挙動を先に測る**（§4 の T2）。
  毎回起きるなら、常駐部が読み直した結果を GPBR1 の `BTN` で渡し、b4 側の読み直しを省いて合計を 1 s のままにする。
- **書き込みの時間**：84 KB = 336 ページの EWP と 2 回の読み。3〜5 秒［推測］。その間 LED は速い点滅、FPGA は起きていないので Dreamcast から見るとドライブ無応答。
- **ウォッチドッグ**：リセット直後の 16 s の WDT は動いたまま。常駐部は復旧のループの中で `WDT_CR` を巻き戻す。`WDT_MR` を書くのはアプリ（今の b4 は無効化）。

### 2-3 更新ファイル

- 名前：**`NETGD.OGF`**（D6 で決定済み。8.3、ルート、FAT32）。純正の `GDEMU.FW` とは別名なので純正の更新と取り違えない。
- 中身：OGFW 形式 3（`tools/fwimage/FORMAT.md`）＝ヘッダ 512 B（マジック、形式 3、種別 0 = アプリ、宛先 0x84000、`layout`、長さ、CHIPID、`payload_crc`）＋ペイロード（アプリのイメージ、末尾 4 B がイメージ自身の CRC）。
- 作り方：`cargo build`（`b4,resident`）→ `fwimage.py build`（記述子とトレーラを封印してからヘッダを付ける）。
  リリースは **`NETGD.OGF` と `NETGD.BIT` を組で**配る（b4 は特定のビットストリームしか受け付けないため、片方だけ替えると起動しない）。
- 書き終えたファイルは消さなくてよい（同じイメージは書かない。常駐部は SD に書かない）。

### 2-4 誰が更新を始めるか（D5 の 3 つを 6.0 でどう使うか）

| 場面 | 始めるのは | 利用者の操作 |
|------|-----------|-------------|
| 普段の更新 | **b4（アプリの要求）**：カードをマウントした直後、FPGA を起こす前に `NETGD.OGF` のヘッダと末尾 4 B を読み、自分の `.image_crc`・長さと違えば `request_recovery()`（GPBR0 ＋ `RSTC_CR`） | PC で `NETGD.OGF` をカードに置き、電源を入れる。LED が速く点滅して数秒後に普通に起動 |
| 書き込み中の電源断・壊れたアプリ | 常駐部（アプリが無効） | もう一度電源を入れるだけ（同じファイルで最初からやり直す） |
| 起動するが動かないアプリ（CRC は正しい） | ボタン | 古い `NETGD.OGF` をカードに置き、ボタンを押しながら電源 |

- ループ止め：GPBR1 の報告に `REQ` があれば b4 はその起動では二度と頼まない（規則 X6、`request_allowed`）。
  常駐部がファイルを拒否した（別基板用・CRC 不一致）場合、電源を入れるたびに「頼む → 拒否 → LED → アプリ」になり、起動が 0.3〜0.5 s 延びる［推測］。LED で気づける。
- b4 側の費用：ルートのディレクトリを 1 回引き、ヘッダの 1 ブロックと末尾の 1 ブロックを読むだけ（数 ms）。FAT の読みは既にある。

### 2-5 b4 の逃げ道との共存

| b4 の仕組み | 常駐部の下でどうなるか |
|-------------|------------------------|
| GPBR4（`B4RN`/`B4FL`/`B4SP`）・GPBR5（ホストの上書き） | 常駐部は GPBR2〜7 に触らない（契約 G3）。`RSTC_CR` のリセットでも GPBR は残る → 今と同じに効く |
| ボタンを押しながら電源（逃げ道 (b)：何も駆動しない） | 常駐部が先にボタンを見る。**カードに違う `NETGD.OGF` が無ければ**常駐部は何も書かずに `BTN` を報告して b4 へ渡す → b4 は報告の `BTN`（または自分の読み）で今までどおり逃げる。違う `NETGD.OGF` があればそちらの更新が優先 |
| 応答中のボタン（短押し＝次のディスク、3 s 長押し＝止まり、b7v3） | 常駐部は関係しない（起動時だけ） |
| 温かい起動（CONF_DONE が High のまま） | 常駐部は FPGA のピンに触らない（契約 P2）。b4 の今の処理がそのまま働く。アプリの要求によるリセットは FPGA を起こす前に出すので、この状態にならない |
| 起動記録 0x9FF00（b4_flash） | 常駐部も更新も触らない（アプリの上限の外）。b4_flash の `image_end()` は `.data` の終わりで判定しているので、`.image_crc` の終わりで判定するように直す |
| SRAM1 の `.b4keep`（0x20083F00） | 常駐部は RAM の内容を引き継がないが、0x20083F00 には書かない（常駐部のスタックと変数は SRAM0 に置く）。`sam3u2e_resident.x` に `.b4keep` を足す |
| RTT（probe-rs のログ） | 変わらない（制御ブロックは RAM を探して見つかる） |

### 2-6 アプリ（b4）の作り直し

1. `main.rs:55` の `compile_error!` から `resident` を外す。
2. `link/sam3u2e_resident.x`：`ORIGIN = APP_BASE`、`LENGTH = 0x9FE00 − APP_BASE`、`.b4keep` の節と ASSERT を `sam3u2e.x` から写す。
3. VTOR は既存の `resident.rs` の `pre_init`。クロックは `embassy-atsam3/resident`（設定済みなら作り直さない）。b4 は `no-board-io` なので、その経路で同じ判定が通るか確かめる。
4. b4 の起動の最初で `boot_report()` を読み、記録ページとログに残す（常駐部の版・結果コード・`BTN`/`REQ`/`WROTE`）。
5. §2-4 の「違う `NETGD.OGF` なら頼む」を、マウントの後・GPBR4 = `B4RN` の前に入れる（ビルド変数で切れるように）。
6. `b4_flash.rs`：判定を `.image_crc` の終わりに。EEFC への書き込みはページ 511 の定数だけ、という今の形を保ち、
   取り決めの「FCR を書く場所」の例外として契約 §5 に書き足す（CI の逆アセンブル検査も「アプリは 1 か所、引数はページ 511 固定」を許すように）。
   ロックした後は、常駐部の領域へは万一でも書けない（FLOCKE）。
7. ビルドの最後に `fwimage.py build` で `NETGD.OGF` を、`fwimage.py seal` で SWD 用の封印済み ELF を出す。

### 2-7 常駐部の本体（新しいクレート `mcu/resident`）

- 単独の `no_std` の実行ファイル、自前のリンカスクリプト（0x80000、16 KB、RAM は SRAM0 の下のほう）。依存は `bootcore` だけ。割り込みなし、書き込み可能な静的変数なし。
- 中身：起動・クロック、PIO（PA20 読み、PB18 の LED）、HSMCI のポーリング読み（1 ビット、CMD0/8/55+41/2/3/7/16/17、SDSC/SDHC）、
  `Flash` の実装（RAM 上の 1 関数：ラッチ → FSR → FCR → FSR のポーリング → タイムアウトなら RAM から `RSTC_CR = 0xA5000005`（PROCRST｜PERRST））、
  GPBR0/1、情報ブロック、`handoff()`、LED の回数。
- feature `dev`：ロックしない、未封印のアプリ（長さ 0 の記述子）を受け入れる。**最初に入れるのはこちら。**
- CI：逆アセンブルで「FCR の番地を作る箇所が 1 つ」「`WDT_MR` の番地が無い」「GPBR は 0x400E1290 / 94 だけ」を検査（契約 §2 の表のホスト欄）。

---

## 3. BBA／ネットワークからの更新（あとで。概略だけ）

基本方針：**ネットワークは「`NETGD.OGF` を SD に置く手段」にとどめ、フラッシュを書くのは常に常駐部**。電源断に強い経路を 1 本に保つ。

1. **b4 にセカンダリ（SD 全体を見せる ATA ディスク）の読み書きを足す**。G2 の設計（`docs/design/bba-sd-write.md`）は ide.rs の
   `handle_disk_read/write` を前提にしており、b4 はまだこれを持たない。b4 の SMC・DMAC の上に移植する。手間 L（3〜5 日、実機 2 回）。
2. Dreamcast 側は既存の G2 の受け手（`netgd-recv` / `netgd-t2`、FatFs）で、PC から `NETGD.OGF`（と `NETGD.BIT`）をカードのルートに書く。
   dcload-ip の `/pc/` から引き取る T1、単体の NGTP の T2 のどちらでもよい。
3. 書き終えたら利用者が本体の電源を入れ直す（または、後で足すベンダーコマンドで b4 が `request_recovery()`）。以後は §2-4 と同じ。
- 採らない案：`0xF9` の RAM 更新プログラム（形式 2）を b4 に戻す。転送中の電源断で文鎮になる窓があり、常駐部の利点を消す。
  MCU に FAT の書き込みを持たせる案も採らない（2E のフラッシュと、壊れたときの影響が大きい）。

---

## 4. 危険、実機の試験、移行

### 4-1 危険

| # | 危険 | 対策 |
|---|------|------|
| K1 | 常駐部のバグは SWD でしか直せない | 開発用（ロックなし）で実機を十分回してから配布用。ホストテストは既にある。Pico の SWD は手元に残す |
| K2 | 常駐部が 8 KB に入らない | 16 KB にする（§2-1）。どちらにしても本物を作って測ってから決める |
| K3 | PA20 の電源投入直後の誤 Low で、意図しない復旧に入る・起動が 1 s 遅れる | b4 と同じ「1 s 後に読み直し」。誤って入っても、違うファイルが無ければ書かない。実機 T2 で頻度と時間を測る |
| K4 | 常駐部の SD 初期化（ポーリング・1 ビット）が b4 のドライバと別物で、あるカードで通らない | ユーザーの手持ちのカード全部で T4。だめなカードは LED 2/4 で分かる |
| K5 | 書き込み中の電源断 | 先頭 2 ページを最初に消し最後に書く → 次の起動は「無効」→ 同じファイルで自動的にやり直す。カードを抜かれていれば LED で待つ |
| K6 | EWP 中に同じプレーンから命令を読んで止まる | RAM 関数・割り込み禁止・FWS = 6・タイムアウトは RAM からリセット（ホストの模型で確認済み、実機は T5） |
| K7 | b4_flash がアプリから EEFC を書く | ページ 511 の定数だけ。ロック後は常駐部に届かない。契約に例外として明記 |
| K8 | ロック後に probe-rs で書き直せるか不明（H4） | ロックは最後の段階で、別に OK をもらってから。だめなら OpenOCD の `flash protect` か ERASE → GPNVM1 を立て直す手順を INSTALL に |
| K9 | `NETGD.OGF` と `NETGD.BIT` の版のずれ | 組で配る。b4 は合わないビットストリームを拒否して逃げ道に入る（今と同じ） |
| K10 | 引き渡しの状態（96 MHz のまま）で b4 の初期化が違う道を通る | 実機 T1 で通常・復旧の後・復旧失敗の 3 経路を確認（契約の H8） |

### 4-2 実機の試験（すべて開発用の常駐部、ロックなし、SWD を付けたまま）

| # | 内容 | 合格 |
|---|------|------|
| T0 | 導入前：今の 128 KB を `probe-rs read` で丸ごと保存（戻し先） | ファイルが残る |
| T1 | 常駐部 ＋ 封印した b4 を書き、普段どおり GDI が起動。3 経路で `__pre_init` のレジスタを SWD で比べる | 本体がゲームを起動、記録ページに常駐部の報告 |
| T2 | PA20：押さない電源投入 10 回、押したまま 10 回。常駐部の判定と時間を報告に | 押さないときに復旧に入らない |
| T3 | 起動時間：電源投入から R14 Low まで、常駐部あり・なし | 差が 50 ms 以下（誤 Low の読み直しを除く） |
| T4 | 違う `NETGD.OGF` を置いて電源 → 書いて起動。同じファイルで電源 → 書かない。別基板用・壊れたファイル → 消さずに LED。手持ちのカード全部 | 表のとおり |
| T5 | 書き込みの速い点滅の最中に本体の電源を切る、を 20 回以上 | 毎回、次の電源投入で自動的に直る |
| T6 | ボタンで古い版に戻す。GPBR4 の逃げ道・GPBR5 の上書き・応答中のボタンが今と同じ | 表のとおり |
| T7 | 記録ページ 0x9FF00 が更新の前後で残る | SWD で読んで一致 |
| T8（後で、別の OK） | 配布用（自己ロック）：GLB でロック確認、ロック後の probe-rs の書き直し手順 | K8 の手順が決まる |

### 4-3 一度だけの移行（SWD、ユーザーの明示の OK が必要）

1. 今の b7v6 の ELF と 128 KB のダンプを保存（T0）。
2. Pico ＋ probe-rs（ATSAM3U2E、100 kHz）で、開発用の常駐部の ELF（0x80000〜）と封印済みの b4 の ELF（0x84000〜）を書く。全消去はしない。GPNVM には触らない。
3. 電源を入れて T1。だめなら、今の b7v6 の ELF を 0x80000 に書き戻せば元どおり（ロックしていないので常にできる）。
4. 以後のアプリの更新は SD だけ。SWD は常駐部そのものを替えるときと、T8 だけ。

---

## 5. 段階と手間［推測］

| 段階 | 内容 | 手間 | 実機 |
|------|------|------|------|
| P1 | 定数：`LAYOUT` を部品ごとに（2E 0x4000）、`APP_BASE` 0x84000、`APP_MAX_LEN` から記録ページを除く。`fwimage`・ベクタ・テストを合わせる | 0.5〜1 日 | なし |
| P2 | `mcu/resident`（開発用）：起動・クロック・PIO・HSMCI のポーリング・RAM の EEFC 関数・GPBR・`handoff()`・LED。大きさを測る。CI に逆アセンブル検査 | 2〜3 日 | なし |
| P3 | b4 をアプリに（§2-6）：ビルド、リンク、報告、自動の要求、b4_flash、`NETGD.OGF` の生成 | 1 日 | なし |
| P4 | 移行と T0〜T7 | — | 2〜3 回 |
| P5 | 配布用（自己ロック）と T8、INSTALL の手順 | 0.5 日 | 1 回 |
| P6 | ネットワーク（§3）：b4 のセカンダリの読み書き、G2 の受け手で `NETGD.OGF` を置く | 3〜5 日 | 2 回 |

P1〜P3 は基板なしで進められる。P4 の前にレビュー（Sonnet）とユーザーの OK。

---

## 6. オーナーに決めてほしいこと

| # | 決めること | 推奨 |
|---|-----------|------|
| U-R1 | 常駐部の大きさ：16 KB／8 KB | **16 KB**。6.0 はフラッシュに余裕があり、直すのに SWD が要る部品を詰め込みたくない |
| U-R2 | 更新ファイルの名前 | **`NETGD.OGF` のまま**（D6 で決定済み。純正の `GDEMU.FW` と混ざらない） |
| U-R3 | 普段の更新の始め方：カードに違う `NETGD.OGF` があれば自動（b4 が常駐部に頼む）／ボタンを押したときだけ | **自動 ＋ ボタンは予備**。純正と同じ「置いて電源」で済む。毎回の起動の費用は数 ms |
| U-R4 | 電源投入時のボタン：違う `NETGD.OGF` があれば更新、無ければ今の逃げ道 (b)／更新と逃げ道を押す長さで分ける | **前者**。押す長さの区別は誤 Low の問題と重なって分かりにくい |
| U-R5 | 常駐部が FPGA を起こすか | **起こさない**（D2 のまま。ビットストリームは SD のファイルで差し替えられる） |
| U-R6 | 旧版をフラッシュに残してロールバックするか | **残さない**（2 本入らない）。戻すときは古い `NETGD.OGF` を置いてボタン。リリースのファイルは保管 |
| U-R7 | 常駐部のロック | **実機の試験（T1〜T7）が全部通ってから、別に OK をもらって**（D4・E6） |
| U-R8 | ネットワークからの更新 | **する。ただし SD にファイルを置くところまで**。フラッシュを書くのは常に常駐部 |
| U-R9 | LED の回数（常駐部は長い点灯を前置き）：2 カードなし／3 ファイルなし／4 読み取り／5 ヘッダ・基板違い／6 ロック／7 書き込み／8 ファイルの CRC／9 書いた後の検査／速い点滅 書き込み中 | **この表で**（`fw-bootloader.md` §2-3 の案。E8） |
| U-R10 | 移行：開発用（ロックなし）の常駐部を SWD で 1 回 | **はい**。書く前に毎回 OK を取る |

**決定（2026-12-04、オーナー）：U-R1〜U-R10 はすべて推奨どおり。** LOG R211 と決定の表。

---

## 7. P1〜P3 の実装（R211）と、実機の前に決まった手順

状態：**ホストとビルドだけ。実機・書き込み・probe-rs は一度もしていない。** Sonnet のレビューと Fable のデバッグの後、書くたびにユーザーの OK を取る。
**Fable のデバッグ（F1〜F6）の後の成果物・手順・試験は §8。この節の表（7-1 の成果物、7-2、7-3）は古い。**

### 7-1 できたもの

| 段階 | 中身 | 確認 |
|------|------|------|
| P1 | `bootcore` の feature `layout-16k`（`board-v60` が有効にする）：`LAYOUT` 0x4000、`APP_BASE` 0x84000、`APP_END` 0x9FE00、ロック領域 8 KB を `LOCK_REGION` として分離、EWP はページ 64〜509 だけ、SLB は 0 と 32。`ogfw::app_differs`。`fwimage --layout 16k`、`seal-resident --elf-out` | bootcore 既定 144 件・`layout-16k` 143 件（電源断の総当たりで常駐部・予備・記録ページが変わらない）、fwimage 60 件、fwupdater 15 件 |
| P2 | `mcu/resident`（開発用、ロックしない）。コード 9,262 B / 16 KB、`.ramfunc` 100 B | `check_resident.py`：16 KB 全体、"NGRS"、RAM 関数から外への分岐なし、`WDT_MR`・GPBR2〜7・SGPB/CGPB・IAP の定数なし。`fwimage inspect` |
| P3 | b4 を 0x84000 に（`link/sam3u2e_resident16.x`）、報告の `BTN` と逃げ道、`NETGD.OGF` の自動要求（マウント直後、`NETGD.BIT` の前）、`b4_flash` は `__eimage`、`NETGD_BUILD_TAG` | `check_sealed_elf`・`check_ogf`（Rust）と `fwimage inspect`（Python）で `NETGD.OGF` が通る。素の b4（0x80000）もビルドできる |

成果物（`H:\OpenGDEmu-b4\tools\pinfind\out\`、コミットしない）：

| ファイル | 大きさ | sha256 | 中身 |
|----------|-------:|--------|------|
| `resident-dev.elf` | 160,012 | af289fc2823c869028f80e5ad82d7b03d0283ebfd3d35bfe7abbc8bd78b88730 | 常駐部（開発用）。0x80000〜0x84000 の 16,384 B を全部書く。領域の CRC 0x03811a81 入り |
| `resident-dev.bin` | 16,384 | b89dfc684799f86be5b256a03e00db870163216491e7cdbb402da6490e383416 | 同じ 16 KB（照合用） |
| `b7v7-app.elf` | 1,554,540 | fbde0aee4b94834fe410af6e9ca4511b8c3cccaacccde8ca4c8193e8b5f3a49e | b4（封印済み）。0x84000〜0x99A00、88,576 B |
| `NETGD.OGF` | 89,088 | 42dac715d6d2c6fa7ca5e6a6bd3dd8971791fb021bf1168851eea182628de6e4 | 上の b4 の更新ファイル（トレーラ 0x81ae0880） |
| `b7v7b-app.elf` | 1,554,636 | 05ef538568142dd9b0771ac68c4295f58e5a2abbcd1c072ef20c94f714db6a1b | 同じ b4、`NETGD_BUILD_TAG=b7v7b`（ログの `tag=b7v7b` だけが違う） |
| `NETGD-b7v7b.OGF` | 89,088 | bdf480da3cd8f59cb2cf100f916bca01f15c0964b5f0d9ccb87be8db8b4b4b91 | その更新ファイル（トレーラ 0x38f54de9）。カードには `NETGD.OGF` の名前で置く |
| `NETGD-bad.OGF` | 89,088 | 2f9881df8506ba6220e02362720c4603ff91663a8522070eee90a56accf841bc | b7v7b の中身の 1 バイトを反転（CRC 不一致の試験用） |
| `b7v7-mono-d01.elf` | 1,515,184 | 415daf9882da5e25aadd6ac59b0456cc9f323fd95204b41de90d6e25da1a86f7 | 今のソースの素の b4（0x80000〜0x94F18、常駐部なし） |
| `b7v6-d01.elf` | 1,514,760 | 65c652bad691093542dbed5f3fc584abe4d0ee1cdf728c83386235222caabbb5 | 既存。R210 の製品。**戻し先** |

ビルド：`mcu/resident` で `cargo build --release`、`python tools/fwimage/fwimage.py --layout 16k seal-resident <elf> -o resident-dev.bin --elf-out resident-dev.elf`。
b4：`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4,resident`、
`fwimage.py --layout 16k seal <elf> -o b7v7-app.elf`、`fwimage.py --layout 16k build --elf b7v7-app.elf --target 2e --format 3 -o NETGD.OGF`。

### 7-2 移行の手順（SWD、1 回。各手順の前にユーザーの OK）

PowerShell。`$O = 'H:\OpenGDEmu-b4\tools\pinfind\out'`、`$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'`。
カードは今のまま（`NETGD.BIT` = v55r、フォルダ 01）。**最初はカードに `NETGD.OGF` を置かない。**

| # | 操作 | コマンド | 期待 |
|---|------|----------|------|
| M0 | 今のフラッシュ 128 KB を保存（読むだけ） | `probe-rs read @P b32 0x80000 32768 \| Out-File -Encoding ascii $O\flash-before-b7v7.txt` | 先頭が b7v6 のベクタ（SP 0x20004000）。0x9FF00 の記録も入る |
| M1 | 常駐部を書く（0x80000〜0x83FFF だけ） | `probe-rs download @P --verify --binary-format elf $O\resident-dev.elf` | verify OK。ここでリセットされても常駐部は 0x84000 に有効なアプリが無いので、SD 復旧で待つだけ（G1・FPGA には触らない） |
| M2 | b4 を書く（0x84000〜0x999FF だけ） | `probe-rs download @P --verify --binary-format elf $O\b7v7-app.elf` | verify OK。0x9FF00 は書かない |
| M3 | GPBR を掃除 | `probe-rs write @P b32 0x400E1290 0`（GPBR0、要求なし）、`probe-rs write @P b32 0x400E12A0 0`（GPBR4、b4 の印） | — |
| M4 | 起動 | `probe-rs reset @P`、または本体の電源を入れ直す | T1 へ |
| 戻す | b7v6 に戻す（いつでも。ロックしていないので可） | `probe-rs download @P --verify --binary-format elf $O\b7v6-d01.elf`、M3、`probe-rs reset @P` | 今と同じ。0x94F08〜0x999FF に b7v7 の残りがあるが使われない |

全消去（`--chip-erase`）はしない。GPNVM には触らない。M1 と M2 は同じ電源のまま続けて行う。

### 7-3 実機の試験 T0〜T7（すべて開発用の常駐部、ロックなし、Pico をつないだまま）

報告の語は `probe-rs read @P b32 0x400E1294 1`（GPBR1）。形は `0x4EB1_FFRR`（FF：0x01 BTN／0x02 REQ／0x04 WROTE／0x08 LOCKED／0x10 SLB／0x20 UNSEALED／0x40 LOCK_UNKNOWN、RR：結果 0 普通／1 復旧済み／2 カードなし／3 ファイルなし／4 読み取り／5 ヘッダ／6 ロック／7 書き込み／8 CRC／9 検査／10 中断）。ロックしないので LOCKED は 0 のまま。

| # | 内容 | 操作 | 合格 |
|---|------|------|------|
| T0 | 戻し先の確保 | M0 のダンプと `b7v6-d01.elf` | ファイルがある |
| T1 | 常駐部を通って普段どおり | M4 の後、ボタンを押さずに電源。カードに `NETGD.OGF` なし | GDmenu（フォルダ 01）が出る。GPBR1 = `0x4EB10000`。RTT に `PF b4 resident report=0x4eb10000`、`PF b4 ogf found=false`、`resident: gen 1 v0.1.0 flags 0x0d` |
| T2 | PA20 の誤 Low | ボタンを押さない電源投入 10 回／押したまま（約 2 s）10 回 | 押さない回はすべて結果 0（BTN なし）。押した回は `0x4EB10103`（BTN、ファイルなし）で、b4 は今までどおり逃げ道 (b)（何も駆動しない、BIOS のメニュー）。LED の点滅は出ない |
| T3 | 起動の時間 | b7v6 と b7v7 で、電源投入から GDmenu までを目で（またはスマホの動画で）比べる | 差が分からない程度（常駐部の分は 30 ms 前後の見込み。PA20 の誤 Low が毎回なら +1 s：T2 で分かる） |
| T4 | 自動更新 | PC でカードのルートに `NETGD-b7v7b.OGF` を `NETGD.OGF` の名前で置く → 電源 | b4 が `PF b4 ogf ... verdict=Ok(true)` → リセット → LED が数秒速く点滅 → GDmenu。RTT に `tag=b7v7b`、GPBR1 = `0x4EB10601`（REQ・WROTE・復旧済み）。次の電源投入は書かない（`0x4EB10000`） |
| T4b | 壊れたファイル | `NETGD-bad.OGF` を `NETGD.OGF` として置く（b7v7b が入っている状態で b7v7 に戻す場合は `NETGD.OGF` を置く） | 常駐部が拒否：LED「長い点灯＋8 回」を 2 回、その後に元のアプリが起動。GPBR1 = `0x4EB10208`。フラッシュの 0x84000〜は変わらない（`probe-rs read` で比べる） |
| T5 | 書き込み中の電源断 | T4 の速い点滅の途中で本体の電源を切る → 入れる。まず 3 回、良ければ 20 回 | 毎回、次の電源投入で常駐部が自分で（アプリが無効なので）書き直して起動。GPBR1 = `0x4EB10401` など（WROTE・復旧済み、REQ は付かないこともある） |
| T6 | ボタンと戻し | 新しい版が入った状態で、古い版の `NETGD.OGF` を置き、ボタンを押したまま電源 | b4 の自動要求より先に常駐部が書き、古い版が起動（BTN・WROTE）。b4 は逃げない。応答中のボタン（短押しで次のディスク、3 s 長押しで静止）と GPBR5 の上書きは今と同じ |
| T7 | 記録ページと常駐部が残る | T4〜T6 の後に `probe-rs read @P b32 0x9FF00 64`（`psmodel.py --b4-prev`）と `probe-rs read @P b32 0x80000 4096` | 記録は有効で seq が続いている（消えていない）。0x80000〜0x83FFF は `resident-dev.bin` と同じ |

T8（ロック）はこの表の外。T1〜T7 が通った後、別にオーナーの OK をもらってから。

---

## 8. Fable のデバッグ（F1〜F6）を直した版（R211 の追記）

**§7-1 の成果物の表、§7-2 の手順、§7-3 の表は、この節が置き換える。§8-2 の成果物と §8-3 の手順は、さらに §9 が置き換える。** 0735522b の成果物は `tools/pinfind/out/old-0735522b/` に移した（書かないこと）。

### 8-1 直したこと

| # | 指摘 | 直し方 | 確認 |
|---|------|--------|------|
| F1 | 引き渡しの待ち 100 µs は 32 kHz の前提。内蔵 RC（約 20 kHz）なら 3 周期で 150 µs、b4 の 1 回だけの WDDIS が無視されうる（16 s 後に B4RN のままリセット） | `WDT_RESTART_TO_JUMP_US` = **2,000 µs**。b4 は起動時に `WDT_MR` を読み、`PF b4 wdt mr=… wddis=…` を出す。WDDIS が効いていなければ SysTick ごとに `WDT_CR` で巻き戻す（結果として今と同じ「ウォッチドッグなし」）。`embassy-atsam3/src/wdt.rs` の古い説明（「開発用の常駐部は WDT_MR を書く」）を直した | bootcore のテスト（≥ 1,000 µs）、b4 のビルド |
| F2 | ボタンで更新した起動（BTN＋WROTE）で、まだ押されているボタンから待機の水準を決める → 離したときに長押しの静止 | `psload::b4::after_resident`：BTN＋WROTE なら「逃げない」かつ待機は High（`Btn::new(0)`）。BTN だけなら逃げ道、BTN なしは今まで | `tests/b4.rs` `r211_button_after_the_resident`（押したままの状態で較正すると離したときに押下と取られることも確認） |
| F3 | 違うが壊れた `NETGD.OGF` で、電源を入れるたびに 10〜15 s | 常駐部：b4 の要求による失敗は LED の回数を **1 回**（ボタンのときは 2 回のまま）。b4：常駐部が中身を理由に拒否した（結果 5 か 8）ファイルの（長さ、トレーラ）を**予備ページ 0x9FE00 に覚え**、同じファイルにはもう頼まない（ファイルが替われば頼む）。結果 2・3・4・6・7・9（直りうる）は覚えない。0x9FE00 は b4 だけが書く（常駐部・更新の許可リストは 509 まで）。書き込みは b4 の記録ページと同じ RAM 関数・同じ規則（ページが消去済みか覚え書きのときだけ、1 起動 3 回まで） | `tests/b4.rs` `r211_ogf_memo_and_action` |
| F4 | 常駐部の FAT は MBR の種類 0x0B/0x0C だけ。b4 は項目 0 を種類によらず読む | 種類を見ない：空の項目（種類 0 かつ開始 0）以外の 4 項目を順に、先頭が FAT32 の BPB なら採る。スーパーフロッピーは今まで通り。b4 が読めるカードは必ず常駐部も読める | `tests/fat.rs` `fat32_behind_any_partition_type_is_mounted`（0x00〜0xFF の 9 種、項目 2、スーパーフロッピー） |
| F5 | 封印した ELF に、CRC が 0xFF として数える未ロードの隙間がある | `fwimage seal` が隙間を 0xFF の PT_LOAD で埋める（プログラムヘッダ表をファイルの末尾へ移す。セクションとシンボルはそのまま） | `test_fwimage.py` `SealFillsGaps`。成果物の ELF はすべて隙間なし |
| F6 | SD の最悪の読みが WDT を超えうる（1 語ごとに 1,000 万回、巻き戻しは 1 ブロックに 1 回） | 待ちごとの上限を 200 万回、データ相は 128 語まとめて 800 万回、試行ごとに `WDT_CR` | ビルド。1 試行は 1 s 未満［推測］ |

テスト：bootcore 既定 145 件・`layout-16k` 144 件、psload 332 件、fwimage 62 件（3 skip）、fwupdater 15 件、すべて通過。netgd の CI の構成と `b4`・`b4,resident` のビルド、2E release-z の大きさの門（余り 5,872 B、変わらず）。常駐部はコード 9,288 B / 16 KB、`check_resident.py` OK。

### 8-2 成果物（`H:\OpenGDEmu-b4\tools\pinfind\out\`、コミットしない）

| ファイル | 大きさ | sha256 | 中身 |
|----------|-------:|--------|------|
| `resident-dev2.elf` | 159,900 | 17355c08b25348f3a18a831482267eac654d9d9d8cc10f4ba68a6f476cffa04c | 常駐部（開発用）。0x80000〜0x84000 の 16 KB を隙間なく書く。領域の CRC 0x0176ea4d |
| `resident-dev2.bin` | 16,384 | 4e85fbb82d985f0bf8d131e19dd93a6a64dc77b0caac4142582cda65b4ed0f15 | 同じ 16 KB（T7 の照合用） |
| `b7v8-app.elf` | 1,567,192 | abf73ec6fee2ade4b4ec07a852bf6d39a0c7eb8ad4c9aa53651a54458b50622f | b4（封印済み、隙間なし）。0x84000〜0x9A000、90,112 B |
| `NETGD.OGF` | 90,624 | 58873ccd1759965b2c489b3d71c987a8e766680e7b111f0b7e8e3aa07ed5ad86 | 上の更新ファイル（トレーラ 0x3b31f696） |
| `b7v8b-app.elf` | 1,567,256 | fbf717923b137b85efa050669c1cddde88e306eb44246a3364429f87132f2aa1 | 同じ b4、`NETGD_BUILD_TAG=b7v8b` |
| `NETGD-b7v8b.OGF` | 90,624 | e48a1c56c7c883c17b3da2e7f5e4bc2df087786dd6be1a6a8e0004a07b4cafa4 | その更新ファイル（トレーラ 0x139f835f）。カードには `NETGD.OGF` の名前で |
| `NETGD-bad.OGF` | 90,624 | 804ce5f81a0f9c7c23209777e56f2e61eec5d992b0155356d3e45ad7862730e8 | b7v8b の中身の 1 バイトを反転（CRC 不一致。ヘッダとトレーラは b7v8b のまま） |
| `b7v8-mono-d01.elf` | 1,517,388 | f22c57fb4c5f7d5d105745fc7593ad90cbb14daf84c4e368e36638818c5c24cd | 今のソースの素の b4（0x80000〜0x94FC8、常駐部なし） |
| `b7v6-d01.elf` | 1,514,760 | 65c652bad691093542dbed5f3fc584abe4d0ee1cdf728c83386235222caabbb5 | 既存（R210 の製品）。**戻し先** |

### 8-3 移行の手順（SWD、1 回。各手順の前にユーザーの OK）

PowerShell。`$O = 'H:\OpenGDEmu-b4\tools\pinfind\out'`、`$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'`。
**M0〜M2 の間は SD カードを抜いておく**（または `NETGD.OGF` が無いことを確かめる）。`--chip-erase` と `--restore-unwritten` は**使わない**。GPNVM には触らない。

| # | 操作 | コマンド | 期待 |
|---|------|----------|------|
| M0 | 保存（読むだけ）：フラッシュ 128 KB、GPBR0〜7、記録ページ | `probe-rs read @P b32 0x80000 32768 \| Out-File -Encoding ascii $O\flash-before-b7v8.txt`<br>`probe-rs read @P b32 0x400E1290 8 \| Out-File -Encoding ascii $O\gpbr-before-b7v8.txt`<br>`probe-rs read @P b32 0x9FF00 64 \| Out-File -Encoding ascii $O\rec-before-b7v8.txt` | 先頭が b7v6 のベクタ。記録は `psmodel.py --b4-prev` で読める |
| M1 | 常駐部（0x80000〜0x83FFF だけ） | `probe-rs download @P --verify --binary-format elf $O\resident-dev2.elf` | verify OK。ここでリセットされても常駐部は SD 復旧で待つだけ（G1・FPGA に触らない） |
| M2 | b4（0x84000〜0x99FFF だけ） | `probe-rs download @P --verify --binary-format elf $O\b7v8-app.elf` | verify OK |
| M2b | 記録ページが残ったか | `probe-rs read @P b32 0x9FF00 64 \| Out-File -Encoding ascii $O\rec-after-m2.txt`、`Compare-Object (gc $O\rec-before-b7v8.txt) (gc $O\rec-after-m2.txt)` | 差なし |
| M3 | GPBR を掃除 | `probe-rs write @P b32 0x400E1290 0`（GPBR0）、`probe-rs write @P b32 0x400E12A0 0`（GPBR4） | — |
| M4 | カードを戻す（`NETGD.OGF` なし）、起動 | `probe-rs reset @P`、または本体の電源を入れ直す | T1 へ |
| 戻す | b7v6 に戻す（ロックしていないのでいつでも） | `probe-rs download @P --verify --binary-format elf $O\b7v6-d01.elf`、M3、`probe-rs reset @P` | 今と同じ |

M1 と M2 は同じ電源のまま続けて行う。

### 8-4 実機の試験 T1〜T7（開発用の常駐部、ロックなし、Pico をつないだまま）

報告は `probe-rs read @P b32 0x400E1294 1`（GPBR1）＝ `0x4EB1_FFRR`。FF：0x01 BTN／0x02 REQ／0x04 WROTE／0x08 LOCKED／0x10 SLB／0x20 UNSEALED／0x40 LOCK_UNKNOWN。RR：0 普通／1 復旧済み／2 カードなし／3 ファイルなし／4 読み取り／5 ヘッダ／6 ロック／7 書き込み／8 CRC／9 検査／10 中断。

| # | 操作 | 合格 |
|---|------|------|
| T1 | ボタンなしで電源、カードに `NETGD.OGF` なし | GDmenu。GPBR1 = `0x4EB10000`。RTT：`PF b4 resident report=0x4eb10000`、`PF b4 ogf found=false`、**`PF b4 wdt mr=… wddis=true`**、`resident: gen 1 v0.1.0 flags 0x0d`。ゲームを 1 分以上動かしてリセットが起きない（F1） |
| T2 | ボタンなしの電源投入 10 回／押したまま（約 2 s）10 回 | なしはすべて結果 0。押した回は `0x4EB10103` で b4 は逃げ道 (b)。LED の点滅なし |
| T3 | b7v6 と電源投入から GDmenu までを比べる | 差が分からない（常駐部の分は 30 ms 前後。PA20 の誤 Low が毎回なら +1 s） |
| T4 | `NETGD-b7v8b.OGF` を `NETGD.OGF` として置き電源 | `PF b4 ogf … act=1` → リセット → LED 速い点滅 → GDmenu、`tag=b7v8b`、GPBR1 = `0x4EB10601`。次の電源投入は書かない（`0x4EB10000`、`act=0`） |
| T4b | b7v8 が入った状態で `NETGD-bad.OGF` を `NETGD.OGF` として置き電源 | 常駐部が拒否：LED「長い点灯＋8 回」を **1 回**、元の b7v8 が起動、GPBR1 = `0x4EB10208`。b4 が `PF b4 ogf: the resident refused … not asking again` と `PF b4 ogf memo w … verify=true`。**次の電源投入では要求しない**（`memo=true act=0`、LED なし）。0x84000〜は変わらない |
| T5 | T4 の速い点滅の途中で本体の電源を切る → 入れる（3 回、良ければ 20 回） | 毎回、次の電源投入で常駐部が自分で書き直して起動（WROTE＋復旧済み） |
| T6 | 新しい版が入った状態で古い版の `NETGD.OGF` を置き、ボタンを押したまま電源。起動したらボタンを離す | 古い版が入って起動（BTN・WROTE）。b4 は逃げない。**離しても静止しない**（F2、RTT に quiesce が出ない）。応答中の短押し（次のディスク）と 3 s の長押し（静止）、GPBR5 の上書きは今と同じ |
| T7 | T4〜T6 の後、`probe-rs read @P b32 0x9FF00 64`（`psmodel.py --b4-prev`）、`probe-rs read @P b32 0x80000 4096`、`probe-rs read @P b32 0x9FE00 4` | 記録は有効で seq が続いている。0x80000〜0x83FFF は `resident-dev2.bin` と同じ。0x9FE00 は T4b の覚え書き（`B4OR`、90112、0x139f835f、CRC）か消去済み |

T8（ロック）は T1〜T7 の後、別にオーナーの OK をもらってから。

---

## 9. Sonnet の書き込み前レビュー（S1・S2・N1・N2）を直した版（R211 の追記）

**§8-2 の成果物、§8-3 の手順は、この節が置き換える**（§8-1 の直しと §8-4 の試験は有効。名前だけ b7v8 → b7v9、`resident-dev2` → `resident-dev3`）。e36324d2 の成果物は `tools/pinfind/out/old-e36324d2/` に移した（書かないこと）。

### 9-1 直したこと

| # | 指摘 | 直し方 | 確認 |
|---|------|--------|------|
| S1 | 常駐部の `clocks()` が、PMC を残すリセット（probe-rs の SYSRESETREQ、ウォッチドッグ、b4 の要求の `RSTC_CR`）の後、MCK が PLLA から出ているまま PLLA を書き直す | `MCKR.CSS` が PLLA なら、先に MCK を主クロックへ移し MCKRDY を待ってから、電源投入と同じ手順（`embassy-atsam3/src/clocks.rs` の `resident` の場合と同じ）。入口の状態（H11）を関数の説明に書いた | 常駐部のビルド、`check_resident.py` |
| S2 | 覚え書きの鍵が（長さ、トレーラ）だけ：コピーに失敗した壊れたファイルを覚えると、同じ長さ・トレーラの正しいファイルを入れ直しても頼まない | 鍵にファイルの中身の CRC-32（カードから読んだ 512〜512＋長さ）を足した。覚え書きの長さ・トレーラが合うとき（と、覚えるとき）だけ b4 が中身を読んで計算（約 90 KB） | `tests/b4.rs` `r211_memoized_bad_copy_then_the_good_file_is_requested` |
| N2 | `b4_flash::ewp` のページの確認が `debug_assert!`（リリースで消える） | 実行時に（0x9FF00、511）と（0x9FE00、510）以外を拒否（何も書かずに 0） | b4 のビルド |
| N1 | 古い説明 | 常駐部 `any_wrote`、`ogfw.rs` の「layout 0x2000」、`update.rs` の `lock_mask_at`「bits 1..」 | — |

テスト：bootcore 既定 145 件・`layout-16k` 144 件、psload 333 件、fwimage 62 件（3 skip）、fwupdater 15 件、すべて通過。netgd の CI の 5 構成と `b4`・`b4,resident` のビルド、2E release-z の門（余り 5,872 B）。

### 9-2 成果物（`H:\OpenGDEmu-b4\tools\pinfind\out\`、コミットしない）

| ファイル | 大きさ | sha256 | 書く範囲・中身 |
|----------|-------:|--------|----------------|
| `resident-dev3.elf` | 160,148 | 7ccbb2b188068362735c510f8567dcfd67ffb857049c236c2c22122f664909a4 | 0x80000〜0x83FFF（16,384 B、隙間なし）。領域の CRC 0xc5680b4b |
| `resident-dev3.bin` | 16,384 | da1ec328ca01f6495e20e2d61f20502d685d36f34f2e91469a45e6768607dee5 | 同じ 16 KB（T7 の照合用） |
| `b7v9-app.elf` | 1,574,804 | cfcd7d2d5050840bf427d5055bc2c894fb88dc4b9330ac1ca8a794955d59f84a | 0x84000〜0x9A1FF（90,624 B、封印済み、隙間なし） |
| `NETGD.OGF` | 91,136 | 1e91c9b6662889c56f3f30e25577f5f2e8d0e1c7e5808fda1655217900529786 | b7v9 の更新ファイル（トレーラ 0x9841d4c5） |
| `b7v9b-app.elf` | 1,574,948 | e371c23564da6a3476f109d229d19df9f859d049abde48a15350871746208791 | 0x84000〜0x9A1FF、`NETGD_BUILD_TAG=b7v9b` |
| `NETGD-b7v9b.OGF` | 91,136 | f2d53e3241a41e3f4358b29eb157946e543e0a17f6ae7cff03fbf56ec3b4a72f | その更新ファイル（トレーラ 0x41ac1c6c）。カードには `NETGD.OGF` の名前で |
| `NETGD-bad.OGF` | 91,136 | f68b9f78532ed452926ed7c123aa1d228f7ffd021c32cb5fa610269685d453ea | b7v9b の中身の 1 バイトを反転（ヘッダ・トレーラは b7v9b と同じ、CRC 不一致） |
| `b7v9-mono-d01.elf` | 1,517,648 | dcec89ae222bbf30549ed833886ee4f1e83e809acc52b05284d5f295b05d807a | 0x80000〜0x94FC7、今のソースの素の b4（常駐部なし） |
| `b7v6-d01.elf` | 1,514,760 | 65c652bad691093542dbed5f3fc584abe4d0ee1cdf728c83386235222caabbb5 | 0x80000〜0x94F07、R210 の製品。**戻し先** |

### 9-3 移行の手順（SWD、1 回。各手順の前にユーザーの OK）

PowerShell。`$O = 'H:\OpenGDEmu-b4\tools\pinfind\out'`、`$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'`。
準備：**予備の SD**（今のカードの写し：`NETGD.BIT` = v55r、フォルダ 01、ルートに `NETGD.OGF` = b7v9 の `NETGD.OGF`）を PC で作っておく。M1 の後に何かあれば、これを挿して電源を入れれば常駐部が b7v9 を書く。**M0〜M2 の間は、どのカードも挿さない。**
`--chip-erase` と `--restore-unwritten` は使わない。GPNVM には触らない。M1 と M2 は同じ電源のまま続けて行う。

| # | 操作 | コマンド | 期待 |
|---|------|----------|------|
| M0 | カードを抜く。保存（読むだけ） | `probe-rs read @P b32 0x80000 32768 \| Out-File -Encoding ascii $O\flash-before-b7v9.txt`<br>`probe-rs read @P b32 0x400E1290 8 \| Out-File -Encoding ascii $O\gpbr-before-b7v9.txt`<br>`probe-rs read @P b32 0x9FF00 64 \| Out-File -Encoding ascii $O\rec-before-b7v9.txt`<br>`probe-rs read @P b32 0x9FE00 64 \| Out-File -Encoding ascii $O\spare-before-b7v9.txt`<br>`python tools\pinfind\psmodel.py --b4-prev $O\rec-before-b7v9.txt` | 先頭が b7v6 のベクタ。記録が有効なら seq を控える。**0x9FE00 の 64 語がすべて `0xFFFFFFFF`**（でなければ止めて相談：b7v6 のイメージは 0x94F08 で終わるので、何かあれば別のもの） |
| M1 | 常駐部 | `probe-rs download @P --verify --binary-format elf $O\resident-dev3.elf` | verify OK（0x80000〜0x83FFF だけ） |
| M2 | b4 | `probe-rs download @P --verify --binary-format elf $O\b7v9-app.elf` | verify OK（0x84000〜0x9A1FF だけ） |
| M2b | 記録ページ | `probe-rs read @P b32 0x9FF00 64 \| Out-File -Encoding ascii $O\rec-after-m2.txt`、`python tools\pinfind\psmodel.py --b4-prev $O\rec-after-m2.txt` | 記録が有効で、seq が M0 以上（M0 で無効・空なら、空のまま）。バイトの一致は求めない |
| M3 | GPBR を掃除 | `probe-rs write @P b32 0x400E1290 0`（GPBR0）、`probe-rs write @P b32 0x400E12A0 0`（GPBR4） | — |
| M4 | 今のカード（`NETGD.OGF` なし）を挿し、起動 | `probe-rs reset @P`、または本体の電源を入れ直す | §8-4 の T1（b7v9 / `resident-dev3` に読み替え） |
| 予備 | M1 の後に起動しない | 予備の SD（`NETGD.OGF` = b7v9）を挿して電源 | 常駐部が b7v9 を書いて起動。だめなら「戻す」 |
| 戻す | b7v6 に戻す（ロックしていないのでいつでも） | `probe-rs download @P --verify --binary-format elf $O\b7v6-d01.elf`、M3、`probe-rs reset @P` | 今と同じ |

試験（§8-4 を b7v9 で）：T4 は `NETGD-b7v9b.OGF`（期待 `0x4EB10601`、`tag=b7v9b`）、T4b は b7v9 が入った状態で `NETGD-bad.OGF`（LED「長い点灯＋8」を 1 回、`0x4EB10208`、`PF b4 ogf memo w … fcrc=…`、次の電源投入は `memo=true act=0`）。**T4c（S2）**：続けて正しい `NETGD-b7v9b.OGF` を同じ名前で置き直して電源 → `memo=false act=1` で要求され、b7v9b が入る（`0x4EB10601`）。T7 の 0x9FE00 は T4b の覚え書き（`B4OR`、90624、0x41ac1c6c、中身の CRC、CRC）。
