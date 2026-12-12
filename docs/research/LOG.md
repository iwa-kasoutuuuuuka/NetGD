# 調査・レビュー・判断の記録（NetGD）

すべての調査、レビュー、検証、設計判断をここに時系列で残す。新しい項目は末尾に追記する（過去の項目は書き換えず、
訂正は新しい項目として「R? の訂正」と書く）。各項目には、担当モデル、問い、結論、根拠（ファイル:行 / URL / コマンド出力）、
Opus による検証の有無、関連ファイルを書く。詳細な文書がある場合はリンクし、ここには要点を書く。

信頼度の表記：**確認済み**（コード・ビルド・テスト・一次資料で確かめた）／ **一次資料** ／ **二次資料** ／ **推測**。

---

## 2026-11-20

### R1 現状把握とビルド復旧（Opus）
- **問い**：このリポジトリは何で、今どこまで動くのか。
- **結論**：OpenGDEMU は GDEMU 互換基板（SAM3U + Cyclone II）用のオープンなファームウェアと FPGA コア。
  README の Status はC版時代のままで、Rust 版ファームは GDI/CDI・CDDA・セカンダリ IDE ディスク・IMAGE_CTL・ボタン切替・
  RAM 実行のファーム更新まで実装済み（実機未検証）。
- **根拠・検証（確認済み）**：
  - rustup の stable が壊れていた（`rustc.exe` 欠落）→ `rustup component remove/add rustc` で復旧（rustc 1.100.0）。
  - ファームのビルドが `-C inline-threshold` の削除で失敗 → `mcu/opengdemu/.cargo/config.toml` から削除（コミット `89350220`）。
  - `cargo build --release` 成功（4E）。`common/lzma` 5件、`common/gamecfg` 9件のテストがパス。
  - Amaranth 0.5.8 + amaranth-yosys 0.50.0.0.post123 を `fpga/amaranth/amaranth_env`（gitignore 済み）に導入し、
    シミュ `test.py` 30 / `test_cdda.py` 3 / `test_timing.py` 5 / `test_top.py` 5 件すべてパス。
  - このPCには probe-rs・podman・docker が無い。
- **関連**：`docs/PLAN.md`

### R2 ドキュメントと実装の食い違い（Haiku 調査、Opus がレビュー）
- **問い**：README / AddressMapMCU / `ide.rs` 冒頭はコードと合っているか。
- **結論**：3つとも古かったので更新（コミット `22a1d14a`）。更新中に見つかった Rust と Python の食い違い（未修正）：
  - `OpenGDEMU.py` の docstring はセカンダリ窓を byte `0x6300_0080`〜（128 バイト）としているが、配線と Rust では byte `0x6300_0100`（+0x80 ワード、256 バイト）。
  - `ide_device.py` の `IDEDevice` docstring が古い（FIFO スロット 9〜11 がスタブ、Data 読みが 0xFFFF など）。
  - `ide.rs` の `read_fifo_depth` のコメントはセカンダリ FIFO を 256 ワードとしているが、定数は 1024（Python と一致）。
  - キャプチャ（slot 20/21）は FPGA で `capture=False` のため常にゼロ。slot 22/23 は名前付き定数なし。
  - slot 19（DMA モードと PIO フロー制御）と slot 5（`set_irr`）は1語まるごと書き込むので、他のビットを消す。
    Opus が FPGA 側（`hw/ide_device.py` の `Case(19)` / `Case(5)`）で確認：今は転送ごとに排他、`set_irr` は ATAPI 側のみなので**無害**。将来の地雷として PLAN に記録。
  - `CMD_PACKET`（0xA0）の振り分けに役割チェックがなく、セカンダリでも `handle_packet` に入りうる。
  - `main.rs` は `fpga-diag` が無効でも slot 14〜18 を毎秒読んでいる（ログ出力だけが無効）。
- **関連**：`docs/AddressMapMCU.md`

### R3 CI の追加（Sonnet）
- **結論**：`.github/workflows/build.yaml` を追加（コミット `73f66113`）。ファームと fwupdater のビルド、ホストテスト、FPGA シミュ4本、
  `main.py` で Verilog を再生成してコミット済みの `out/OpenGDEMUCore.v` と一致するかの検査。
- **根拠（確認済み）**：ローカルで再生成した Verilog はコミット済みのものと**バイト一致**（364,190 バイト）。YAML の構文も確認。
- **未検証**：GitHub 上での実行（push していない）。

### R4 HAL の警告掃除とバイナリ差分（Haiku、Opus が判断）
- **結論**：`mcu/embassy-atsam3/src` の警告をすべて解消。4通りの feature の組み合わせすべてでビルド成功（コミット `38a9c4eb`）。
- **バイナリ差分**：作業ツリー同士の比較でファームの差は 60 バイト（.text 4、.rodata 56）。panic の行番号と定数の並び順。
  クリーンなツリー同士の比較で出た 37KB の差は、ビルド場所（パス）の違いによるもので無効（HEAD 同士でも 13KB 差が出た）。
- **判断（Opus）**：変更は未使用 import の削除、未使用関数の削除と cfg による囲い込み、未読フィールドの改名だけで、言語仕様上、動作は変わらない → **採用**。
  「バイナリ完全一致」は厳しすぎる代用指標だった。
- **訂正**：エージェントが「`OpenGDEMU.rbf` が未追跡」と報告したが誤り。`git ls-files` で追跡済みを確認（CI に影響なし）。

### R5 ユーザーの BBA 開発ツールの知見（Opus が読解）
- **出典**：https://github.com/iwa-kasoutuuuuuka/Dreamcast-Dev-Tools-for-BBA の `KNOWHOW_ja.md`（ユーザー自身の実機検証）。
- **要点（実機確認済み）**：BBA 転送は dcload-ip 2.0.3 で約 4.3〜5.5 MB/s、HIT-0300 は約 1 MB/s。直結・固定 IP で動く。
  `/pc/` への 128 KB の一括書き込みで dcload-ip が固まり、4 KB ずつ + fflush なら安定。noexec は電源の入れ直しでしか直らない。
  ping の応答は dcload が空いている証拠にならない。KOS 2.3 では `/cd/` リダイレクトが動かない。
  GDEMU の SD は MBR パーティションありの FAT32（スーパーフロッピーは起動しない）、フォルダは `01` からの連番（`01` = GDmenu）、ルートに `GDEMU.ini`。
- **反映**：G2 設計（R8）と G3 の差分表（R7）に渡した。

### R6 GDEMU 6.0 基板の実物（ユーザーの写真、Opus が読解）
- **結論（確認済み：刻印の目視）**：MCU は **ATSAM3U2E**（v5.5 は SAM3U4E）、FPGA は **AGM AG16KDDF256**（v5.5 は Cyclone II EP2C5）。
  水晶は 12 MHz / 11.2896 MHz、74HC04D、1117-1.2 LDO、6201E（SOT-23）。ヘッダは 5 / 3 / 8 / 2 ピンで表記なし。
  **FPGA 用の外付け SPI フラッシュは両面とも無い**（裏面写真で確認）。
- **関連**：`docs/boards/gdemu60/README.md`、写真 `top.jpg` / `bottom.jpg` / `bottom-closeup.jpg`（重複の1枚はハッシュ一致を確認して削除）。

### R7 GDEMU 6.0 と本家機能の調査（Sonnet）
- **詳細**：`docs/research/gdemu6-and-parity.md`
- **要点**：
  - 公式の GDEMU に「6.0」は無い（公式はハード v5 / v5.1、ファーム最新 5.20.5）→ 6.0 はクローン独自の名称（一次資料）。
  - SAM3U2E：フラッシュ 128 KB 単一プレーン。既存の `sam3u2e` feature で HAL の書き換えは不要、`DEFMT_LOG=off` 必須。
  - AG16K は JTAG / AS / PS でコンフィグできるとされるが、PS のピン・タイミング・ビットストリームのサイズは非公開。
  - Dreamcast-Talk の「RISC-V + CPLD」説は実物と矛盾（信頼できない）。
  - 本家との差分の上位5件：番号フォルダ方式と既定マウント／GDmenu・openMenu の切替コマンド／ボタンの番号順送り／`GDEMU.ini`／活線挿抜と SD からのファーム更新。
- **Opus の検証（確認済み）**：「設定が無いと空のまま起動する」を `gdi.rs` の `load_default` で確認。INSTALL.md §9 の「最初に見つけたものをマウント」は**実装と食い違う**（未修正）。

### R8 BBA 経由の SD 書き込み設計（Fable）
- **詳細**：`docs/design/bba-sd-write.md`
- **方式**：FAT32 を持つのは Dreamcast 側アプリ（KOS + FatFs + `g1ata` でセカンダリ IDE ディスクに直接書く。`f_expand` で領域を先に確保）。
  転送は T1（dcload-ip の `/pc/` から取得、PC 側はユーザーのツールにプリセット1つ）→ 後で T2（単体 TCP プロトコル NGTP）。
  確定は記述子を `.NGP` で書き、最後にディレクトリエントリの拡張子3バイトを書き換える1セクタの書き込み1回。
  不採用：PC がファイルシステムを持つブロック中継方式（回線が切れると FAT が壊れる）、MCU がファイルシステムを持つ方式（スタック約 2 KB と1ブロック書き込みが制約）。
- **ファーム変更**：必須 F1〜F5、推奨 F6〜F8・F13、性能 F9〜F12（PLAN の G2-2 に列挙）。
- **Opus の検証（確認済み）**：
  - F4：`embassy-atsam3/src/hsmci.rs` の `write_multi_begin` が `count > 0xFFFF` を拒否する → LBA48 の 65536 セクタ書き込みは必ず失敗。
  - F2：`ide.rs` の `handle` に FLUSH CACHE（0xE7/0xEA）の分岐が無く、既定の ABRT に落ちる。
  - F1：`button.rs` の `on_press` が `next_of_mounted` で SD を読む → 書き込み中に割り込む経路がある。
- **主なリスク**：SD 書き込み速度が未計測（1 GB で 17〜35 分の見積もり）、G1 バスのビット化け、KOS `g1ata` との組み合わせが実機未検証、
  確定処理が FatFs の内部構造に依存、ASCII 以外のフォルダ名はマウント不可、99 トラック級の GDI は `MAX_EXTENTS` 96 を超える。

### R9 ディスクイメージ解析の切り出し（Sonnet、Opus が再検証）
- **結論**：`common/discimg` を新設し、GDI/CDI 解析と ATAPI 応答（TOC / REQ_SES / REQ_STAT / GET_SCD）をホストでテスト可能に（コミット `73cd4223`）。
  テスト45件（旧コードの逐語コピー `tests/oracle` との 3000 ケースのランダム比較を含む）。
- **サイズ**：4E +28 バイト、2E +212 バイト（2E の空き約 20 KB）。`.bss` 不変。
- **意図した唯一の挙動差**：REQ_STAT と GET_SCD が cdda のスナップショットを1回だけ取るようになった。
- **テストで現状の挙動を固定した疑わしい点（未修正）**：
  1. スペース入りの引用符付き GDI ファイル名に非対応。
  2. **トラック2本の CDI（音声 + データ）でセッション2が返らない**（`boot_area_lba` が 3 番以降のトラックが無いと 45000 を仮定）。
  3. ファイル名の上位バイトは UTF-8 で2バイトに数えられ、32 バイト制限に効く。
  4. 巨大な入力でのオーバーフロー（旧コードと同じく wrapping）。
  5. `build_req_ses_reply` の `_gdi` 引数は無視されたまま。
  6. TOC の `first_ctrl` が、その領域のトラックではなく表全体で最初に見つかった同番号のトラックから取られる。
- **Opus の再検証（確認済み）**：discimg 45 / lzma 5 / gamecfg 9 件パス、4E・2E 両方のビルド成功、HAL の4通りの組み合わせで src 由来の警告ゼロ、
  P4 より前のコミット（`22a1d14a`）でもビルド成功（別の作業ツリーで確認）。
- **注意（確認済み）**：`.cargo/config.toml` の `-Map=target/openmenu.map` は相対パスなので、`--target-dir` で別の出力先を指定するとリンクが失敗する。

### R10 web 調査：未解決項目（Sonnet、Opus が一部を一次資料で検証）
- **詳細**：`docs/research/web-findings-2026-11.md`
- **要点**：
  - **GDmenu / openMenu の切替コマンド**（一次資料、**Opus が原文を確認**）：openMenu `src/openmenu/src/backend/gdemu_sdk.c`。
    ATAPI PACKET `0x52`：`52 82 lo hi` = 番号 N（1〜999、0 = 既定）をマウント、`52 81 55|44` = 次／前、`52 00` = 8 バイトのバージョン。
    NetGD の `ide.rs` に `0x52` の処理は無い（grep で確認）。
    バージョン応答のバイト順の「食い違い」は、16 ビット単位の転送をリトルエンディアンで読んだ結果として説明がつく（Opus の判断）。
  - メニューは SD を直接読まず、メニューディスク内の `OPENMENU.INI` の番号 = SD のフォルダ番号。切替後は約 10 秒以内に READY が必要。
  - 本家 `GDEMU.ini` のキーと挙動、フォルダ桁数（2〜4 桁）、`disc.*` の 8.3 名、ボタンは最後の次が `01`、活線挿抜、`reset_goto`、
    `GDEMU.FW` によるファーム更新（ライトプロテクトを LOCK にして挿す）。`image_tag` は公式ページに無い。
  - **AG16KDDF256 = FPGA + Cortex（200 MHz、SRAM 128 KB）+ DDR 128 Mbit + SPI フラッシュの1パッケージ品**（AGM データシート）。
    R6 の「外付け SPI フラッシュが無い」と整合する。6.0 が内蔵フラッシュから起動するのか、MCU が PS で送るのかは配線の実測が必要。
  - オープンなツール：`pablomarx/rodinia`（Supra を解読。付属 Yosys `synth_agm` → `.vqm` → `af`、PLL は `alta_pllx`）。nextpnr は AG1K のみ。
  - KOS `g1ata` は 2.1.0 から。IDENTIFY の word 63 bit2 が無いと PIO のみ。FLUSH CACHE は BSY|DRQ が落ちるのを待つだけ（タイムアウトなし）。
    `lftpd` と `speedtest` のサンプルが G2 で流用できそう。
  - **CDI のセッション2**：Flycast は CDI 記述子の各セッション先頭トラックの `start_lba + pregap` を返す（固定値なし）。
    NetGD の 45000 固定は GDI 向けの仮定 → R9 の疑い2を裏づける。
  - ODE のビット化けや DMA タイミングの公開資料は見つからない（ロジアナでの実測が唯一の道）。
- **未解決**：6.0 で FPGA をコンフィグする主体と PS の配線、AG16K の PS ピンとビットストリームのサイズ、Supra の入手とライセンス、
  `0x52` の他のサブコマンドと切替後の SENSE の系列、`image_tag` の実在、SD のライトプロテクト検出の有無、
  CDI の `start_lba`・pregap・FAD の関係（11700 と 11702 の差）、BBA 上の KOS TCP 実測値、G1 バスのビット化けの原因。

### R11 ここまでの成果のデバッグ（Fable、web の一次資料とも照合）
- **対象**：`main..netgd/foundation` の6コミット。
- **結論**：**ブランチが持ち込んだ機能的な退行は無い**。discimg への移行は旧実装とバイト一致
  （差分の読解、既存の 3000 件スイープ、追加の差分ファズ 80 万件 = CDI 40 万・GDI 40 万で不一致ゼロ）。
- **A：ブランチが導入した問題**
  - A-1（低、実測）：GDI マウント経路のスタックが約 +64〜140 バイト（`load_by_name` のフレーム 2748 → 2812 バイト、`PoolSink::push` と
    `strip_quotes` が非インライン化）。2E のスタックは約 7952 バイトで、マウント経路が約 5.1 KB を使う。溢れるかは静的には確定できない。
    IDE のホットパス（`handle_packet` など）のフレームは不変。
  - A-2（情報）：`tests/oracle/mod.rs` は逐語コピーではなく意味的に等価な写し（static → 引数、`ShortFileName` → `String<32>` など。ヘッダに明記）。
    関数単位で旧コードと突き合わせ、算術・分岐・エラー順序は同一 → スイープは有効。ただしオーバーフロー域は比較できていない（コード読解でのみ担保）。
    80 万件の差分ファズは恒久テストに加える価値がある。
  - A-3（低、推測）：CI の Python 3.12 で Verilog の再生成結果が 3.10 と同じかは未確認。
- **B：問題なしと確認**：GDI/CDI パーサのエラー写像と失敗時の部分状態、ATAPI 応答4種、static の寿命、defmt 配線、HAL の feature
  （`systick::init` の呼び出し側は元から `time-driver` 内、割り込みハンドラは不変）、LF の新規クローンでのファームビルド
  （相対 `-Map` パス・`xz`・fwupdater の入れ子ビルド含む）、インデックスは全ファイル LF、`OpenGDEMUCore.v` にパス属性なし、
  `docs/AddressMapMCU.md` のスロット 0〜31 が `ide_device.py` と一致。
- **C：ドキュメントとコードの食い違い**
  - C-1（確認済み、**修正**）：`ide.rs` 冒頭の「unit attention は REQUEST SENSE で読まれるまで報告」は誤り。実装は最初の1コマンドに1回だけ返す
    （`ide.rs` の `state.unit_attention = false`）。Opus が確認してコメントを修正。
  - C-2（**修正**）：README の「実機で未確認」は、上流のコード中の実機検証の記述（例：`ide.rs` の "Verified via dcload-serial against a stock GDEMU"）と紛らわしい
    → 「このフォークとしては未確認」に修正。
  - C-3（未修正、ブランチ以前から）：`mcu/opengdemu/Cargo.toml` の sam3u2e の説明にある `MAX_IMAGES` はソースに存在しない。
- **D：上流から引き継いだ挙動の疑い**（main でも同じバイト列。参照：Sega SPI 仕様 v1.30 https://segaretro.org/images/7/72/Cdif131e.pdf 、
  Flycast `core/hw/gdrom/gdromv3.cpp` と `core/imgread/`、KallistiOS `kernel/arch/dreamcast/hardware/cdrom.c`）
  - D-1（高、確認済み）：トラック2本の CDI（音声 @0、データ @11702）で `REQ_SES(2)` が ABRT。Flycast は `xx 00 02 00 2e 4c` を返す。
    `prefetch_ip_bin` も範囲外の 45000 を読む。R9 の疑い2・R10 の Flycast の調査と一致。
  - D-2（中、確認済み・**Opus もコードで確認**）：GET_SCD format 1 が BCD/MSF（`common/discimg/src/atapi.rs` の `bcd`・`put_msf`）。仕様と Flycast はバイナリ FAD。
  - D-3（中、確認済み）：REQ_STAT のバイト1に Disc Format（上位4ビット）が無い。CDB バイト2の開始アドレスを無視。
  - D-4（中、推測）：GDI の REQ_SES のセッション数が1（Flycast は2）。コード内コメントは「純正は1」と主張 → 実機で要確認。
  - D-5（低）：GET_SCD format 0 の R〜W ビット、lead-out の CTRL、REQ_SES のバイト0、CDI の lead-out（1 FAD 差）と pregap の扱い。
  - 仕様と一致した点：TOC エントリのニブル順、first/last エントリ、CDI の area 1、Standby 時の FAD 0x96、オーディオステータス値。
- **対応**：D と A-1 は `docs/PLAN.md` に課題として登録。実機と比べるまで挙動は変えない。

### R12 GitHub への公開（Opus）
- `upstream` = cepawiel/OpenGDEMU、`origin` = https://github.com/iwa-kasoutuuuuuka/NetGD（公開リポジトリ）に設定し、`main` を push。
- README を NetGD の入口として書き直した（日本語 + 英語の要約）。

### R13 G3：`0x52` 切替コマンドと番号フォルダの設計（Opus 設計、Sonnet 実装中）
- **openMenu の使い方（一次資料、Opus が確認）**：`src/openmenu/src/backend/gdemu_control.c`。ゲーム起動時に `gdemu_set_img_num(slot)`
  （= `52 82 lo hi`）を送り、`wait_cd_ready()` で `cdrom_reinit()` が成功するまで 20 ms × 最大 500 回待つ。コマンドのエラーは見ない。
  `gdemu_get_version`（`52 00`）は呼ばれていない（`main.c` の `gdemu_set_img_num(1)` もコメントアウト）。
- **設計**：
  1. 番号フォルダ：ルート直下の 2〜4 桁の数字だけの名前（値 1 以上）を番号 N とする。名前→番号と次・前の巡回は `common/discimg::slot`（ホストテスト）。
  2. 既定のマウント：選択中 → GDEMU.CFG → **フォルダ 01**（本家と同じ）。
  3. `0x52`：`82` = 番号でマウント（0 = 既定。番号が無ければ今のディスクに触らずエラー）、`81 55/44` = 次／前（欠番は飛ばす）、
     `00` = 8 バイトのバージョン（ブートローダ 0.0.0、FW は互換レベル `GDEMU_COMPAT_VERSION` = 5.20.0）。
     `0x52` は unit attention の割り込みと「ディスクなし」チェックの対象外（メニューのコマンドを握りつぶさないため）。
  4. ボタン：`GAME.CFG` の `next` を優先し、無ければ番号順の次（最後の次は 01）。
  5. マウント処理の重複（IMAGE_CTL と ボタン）を `mount_named` にまとめる。
  6. INSTALL.md §9 の誤り（「最初に見つけたものをマウント」）と Cargo.toml の `MAX_IMAGES` の記述を直す。
- **判断の理由**：番号が無いときにディスクを外さないのは、openMenu がエラーを見ずに READY を待つため、外すと 10 秒待った末に空のドライブで起動を試みるから。
  バージョンを 5.20.0 互換とするのは、本家の最新ファーム（5.20.5）相当の機能を前提とするメニューに合わせるため（openMenu 自体は見ていない）。

### R14 G3：`0x52` と番号フォルダの実装（Sonnet 実装、Opus がレビューして1件修正）
- **実装（Sonnet）**：
  - `common/discimg/src/slot.rs`：`number_of`（2〜4 桁の数字、値 1 以上、先頭ゼロ可）。
  - `gdi.rs`：`for_each_slot`（ルートを1回走査、拡張子のないディレクトリの 8.3 名だけ）、`folder_for_number`、`mounted_number`、`step_folder`。
    `load_default` は 選択中 → GDEMU.CFG → フォルダ 01 → 空。
  - `ide.rs`：`mount_named` に重複していたマウント処理を集約（IMAGE_CTL・ボタン・`0x52`）。`handle_gdemu_cmd`：
    `52 82 lo hi`（0 = 既定。番号が無ければ ILLEGAL REQUEST でディスクはそのまま）、`52 81 55/44`（次／前）、
    `52 00`（応答 `00 00 00 00 00 00 14 05` = ブートローダ 0.0.0、FW 5.20.0）、それ以外は ILLEGAL REQUEST。
    `0x52` は unit attention の割り込みの対象外（UA は保留のまま）。「ディスクなし」で事前に弾く処理は元々無かった（TEST UNIT READY と CD_READ が個別に確認）。
  - 名前は async フレームに置かず、同期関数 `stage_folder` で `MOUNT_NAME` の static に解決する → IDE タスクのフレームはむしろ縮小
    （2E の `handle` 128 → 96 バイト、4E の `handle_packet` 208 → 168 バイト）。
  - `button.rs`：`GAME.CFG` の `next` を優先し、無ければ番号順の次。
  - INSTALL.md §9 を番号フォルダ方式に書き直し、Cargo.toml の存在しない `MAX_IMAGES` の記述を削除。
- **Opus のレビューで見つけた問題（修正済み）**：`step_folder` が欠番ごとにルート全体を読み直していた（最大「最大番号」回）。
  `01` と `2024` があると、次へ進むだけでルートを約 2000 回走査し、ATAPI コマンドの処理中に数分止まってホストがタイムアウトする。
  → `discimg::slot::Nearest`（「今より大きい中で最小、無ければ全体の最小」を1回の走査で選ぶ。Prev は逆）に置き換え、走査は合計2回に。
  `step` と `max_number` は不要になったので削除。テストを書き直し（欠番・年号名のフォルダ・今の番号が無い場合・重複・空）。
- INSTALL.md の `GDEMU.CFG` の例（`image=SONICADV`）を、新しいフォルダ例に合わせて `image=02` に直した（Opus）。
- **検証（確認済み、Opus）**：discimg 53 / lzma 5 / gamecfg 9 件パス。4E・2E とも警告は従来の 13 件のみ。
  サイズ（text）：4E 150160 → 153352（+3192）、2E 110484 → 113200（+2716、空き約 17 KB）。`.bss` 不変。
- **未確認・既知の制限**：実機未検証（openMenu からの切替、切替後に READY になるまでの時間）。番号は 8.3 名だけで判定するので、
  LFN だけの `01 Title` のような名前は番号として扱わない。`52 82` は `0xE0` の名前の受け渡し用バッファ `MOUNT_NAME` を共用する
  （`0xE0` の名前を分割送信している途中に `0x52` が来ると上書きされるが、現実には起きないと判断）。

### R15 G2：ファーム必須修正 F1〜F5・F13 の方針（Opus、Sonnet 実装中）
- 設計書（`docs/design/bba-sd-write.md` §4.1）どおり F1〜F5 と F13 を実装する。Opus が補足した点：
  - **F5 はハードリセット（G1 の RSTn）のときだけ**メディアを戻す。SRST（Device Control）は KOS の `g1ata` 初期化で出うるうえ、同じバスの両デバイスに効く。
    SRST で戻すと、書き込みアプリが初期化した直後に GD イメージが再マウントされ、以後の書き込みが全部 ABRT になる。
    FPGA が見分けられる情報（RSTn のエッジ数 slot 16、`HW_IN_RESET`）で区別できなければ実装しない。
  - **F13** の機能ビットは実装済みのものだけを立てる（bit2 = DMA の公表）。bit0（書き込みセッション）と bit1（検査値）は 0。
  - IDENTIFY のワードと 65535 セクタ以下への分割は、`common/discimg::ata` の純粋関数にしてホストテストする。

### R16 G2：F1〜F5・F13 の実装（Sonnet 実装、Opus がレビュー）
- **実装**：
  - F1：`button.rs` の `on_press` は `!media_present()` なら何もしない（SD に触らない）。`service_swap_request` も取り出し中は要求を捨てる。
    `0x52` と IMAGE_CTL のマウントは取り出し中も許可（ホスト自身の操作のため）。
  - F2：Disk 役の `handle` に FLUSH CACHE（0xE7）・FLUSH CACHE EXT（0xEA）を追加。`CMD_NOP` と同じ完了（エラー 0、DRDY|DSC、INTRQ）。Packet 役は従来どおり ABRT。
  - F3：`stage_identify_disk` でワード 49 = 0x0300（LBA + DMA）、ワード 63 = 0x0407（MWDMA 0〜2 対応、2 を選択）。SET FEATURES 0x03 は元から受理。
  - F4：`handle_disk_write` を `discimg::ata::runs(lba, count, 32768)` で CMD25 の区間に分割。32768 セクタ以下は従来どおり1回の CMD25。
    読み出し側は `fetch_run` が小さい区間しか渡さないので同じ不具合は無い（報告どおり）。
  - F5：**RSTn の立ち下がりカウンタ（slot 16 の上位バイト）が前回から変わり、かつ取り出し中**のときだけ `load_media` でプライマリにメディアを戻す
    （`ide.rs` の `service_hard_reset`、`ide_task` のループで毎回呼ぶ）。
  - F13：`OGDM_PROTOCOL_VERSION` 2 → 3。VERSION 応答のバイト5 = 機能ビット 0x04（bit2 = DMA の公表のみ）。
  - `common/discimg::ata`（`advertise_mwdma`、`runs`）とテスト9件。
- **Opus の確認（確認済み）**：
  - F5 の区別の根拠：`fpga/amaranth/hw/ide_device.py:227` で `in_reset = ~ide_rstn | srst`（HW_RESET_SEEN / HW_IN_RESET は SRST と区別できない）。
    一方、`ide_device.py:897-910` の `diag_rstn_falls` は `ide_rstn` を2段の同期化 FF に通したものだけを数え、SRST は数えない。
  - F4 のエラー処理：区間内の失敗は `break` → その区間を `end()`（CMD12）で閉じる → 外側も抜ける。正しい。
  - テスト discimg 62 / lzma 5 / gamecfg 9 件パス。4E・2E とも警告は従来の 13 件のみ。
    サイズ（text）：4E 153352 → 153620（+268）、2E 113200 → 113124（-76）。`.bss` +24 バイト（タスクの future が大きくなった）。
    IDE タスクのホットパスのフレームは不変。ボタンタスクのフレームが +8 バイト。
- **未確認・リスク**：すべて実機未検証（KOS が DMA を使うか、`g1_ata_flush` の成功、65536 セクタの分割、ハードリセット後の再マウント）。
  **F5 の前提**：書き込みアプリの実行中に Dreamcast 側が RSTn を動かさないこと。KOS の `cdrom_init` などが RSTn を出す場合でも、
  それがアプリの「取り出し」より前なら影響しないが、取り出し後に出すと書き込み中に再マウントされる。実機の UART ログ
  （`service_hard_reset` のログ）で確認が必要（設計書 11 章の質問4と同じ）。リセット処理は IDE タスクが起きたとき（コマンドやボタン）にだけ走る。

### R17 方針相談：純正ファームの GDEMU 6.0 を Dreamcast + BBA 経由で使って得られる情報（Opus の見解）
- **前提（ユーザー）**：GDEMU 6.0 は手元にあるが PC と直接はつなげない。Dreamcast に装着し、BBA 経由で PC とはつなげる。
- **得られる情報（Opus の見解）**：Dreamcast 上の KOS プログラム（dcload-ip で起動）は、G1 の ATA レジスタを直接叩いて
  GD-ROM（= 純正ファームの GDEMU）にコマンドを送れる（openMenu の `gdemu_sdk.c` と同じやり方）。結果は `/pc/` に 4 KB ずつ書けば PC に残る。
  1. **純正の応答の「正解データ」**：TOC・REQ_SES・GET_SCD・REQ_STAT などの生バイトを GDI / 2 トラック CDI で取得 → R11 の D-1〜D-5
     （NetGD が仕様や Flycast と食い違う点）を、純正に合わせるべきかどうかの判断材料になる。discimg のテストの期待値にできる。
  2. **`0x52` の実際の挙動**：`52 00` の応答バイト、`52 82` 後の SENSE の系列と READY までの時間（R10 の未解決項目）。
  3. **本家の性能の基準値（G3-3）**：コマンドの応答時間、CD_READ のスループット、シーク時間、切替にかかる時間。
  4. **データの完全性**：既知のセクタを読み、PC 側の元データとハッシュを比べる → 純正でも G1 バスのビット化けが起きるかの基準。
  5. **本家の SD 運用（G3）**：`GDEMU.ini` の各キー、フォルダ番号の規則、活線挿抜などを実機で確認。
- **得られない情報**：基板の中身（MCU と FPGA の配線、AG16K のコンフィグ方式、ピン割り当て）。Dreamcast 側からは見えない。
  → G1 の移植には、テスターでの導通確認と、最初の書き込みに SWD プローブ（Raspberry Pi Pico など）が要る。
- **NetGD を書き込んだ後**：BBA が主なデバッグ経路になりうる。6.0 には UART ヘッダの表記が無いので、ファームのログを独自 ATAPI コマンドで
  読み出して BBA で PC に送る経路を作れる。ファーム更新も `0xF9`（セカンダリ経由）で BBA から行えるので、SWD が要るのは最初の1回だけ。
  ユーザーの Dreamcast-Dev-Tools-for-BBA の `dc_auto` で、実機の回帰テストを自動で回せる。
- **注意**：純正ファームに未知のコマンド（特に未知の `0x52` サブコマンドやベンダーコマンド）は送らない。ファーム更新や初期化を
  起こすものが混じっている可能性がある。既知の読み取り系コマンドだけを使う。
- **提案**：KOS のプローブツール（仮称 `tools/gdprobe`）を作り、同じテストを純正と NetGD の両方で走らせて結果を比較する（差分テスト）。

### R18 `0x52`・番号フォルダと G2 修正のデバッグ（Fable）
- **対象**：`e99a7cce~1..74946ae1 -- mcu common`。データを壊す確定的な欠陥は無し。検証はコード追跡・ビルド・逆アセンブル・KOS master `g1ata.c` との照合。
- **欠陥（修正を Sonnet に依頼中）**：
  1. **（確認済み、実害あり）イメージの無い番号フォルダに「次へ」で進むと、マウントに失敗してドライブが空になり、F1 によりボタンも効かなくなる。**
     `mount_named` が検証前に `MEDIA_PRESENT=false` にし、`load_by_name` は `.gdi/.cdi` が無いと `remember()` より前に戻るので `SELECTED_NAME` も古いまま。
     `52 81` でも毎回同じ空フォルダを選んで先に進めない。`52 82 n` も「番号はあるがイメージ無し」だと R13 の「ディスクを外さない」が守られない。
  2. （事実は確認済み、影響は推測）マウント時に SECNR のディスク形式（上位ニブル）を更新していない。`52 82` で GDI → CDI に切り替えた直後に状態を読むと古い形式が見える。
  3. （確認済み、発生確率は低い）取り出し中の CD_PLAY が `media_present()` を見ないので、cdda の SD 読み出しが書き込み中の CMD25 に割り込みうる。
  4. （確認済み、既存）`handle_disk_write` が `Stall::Reset` 後も完了ステータスを書く（`send_data_in` はリセット時に書かずに戻る）。
  5. （軽微）UA 保留中に `0x52` が失敗すると sense key が 6 → 5 に変わる。Dreamcast が使う REQ_ERROR は常にゼロなので実害はほぼ無い（修正しない）。
  6. （軽微）MWDMA を公表したのに IDENTIFY のワード 65/66 が 0（0x0078 が整合）。ワード 53 は 0x0007 で bit1 は立っている。
  7. **バージョンの符号化**：openMenu の注記は `00 00 14 05` を「5.14.0」としている → **版番号は BCD**。NetGD は 5.20 のつもりで `0x14` を返しており、5.14 に見える。
     ほかにコメントの誤り（VERSION の予約バイト数、「KOS の `g1_ata_init` が SRST を出す」→ KOS master の `g1ata.c` に SRST は無い。F5 の実装には影響しない）。
- **正しいと確認**：データ無しパケットの完了手順と openMenu の割り込み待ちの整合、`52 00` の2回の INTRQ、8.3 名の完全一致（`02 Title` に誤爆しない）、
  スタック（`stage_folder` → `step_folder` → `folder_for_number` は既存のマウント経路より浅い）、F1 の順序、F2 と KOS `g1_ata_flush` の整合、
  F3（KOS は `data[63] & 4` だけで WDMA2 を有効化）、F4 の区間境界の PIO/DMA と添字、F5 のカウンタの初期化と電源投入時の挙動、F13。
- **テストの穴**：`mounted_number` の trim、`for_each_slot` のフィルタ、マウント失敗時の進み方、ファーム側の `WRITE_RUN ≤ 0xFFFF`、実際の IDENTIFY ブロック全体は固定されていない。

### R19 プローブツール `tools/gdprobe` の方針（Opus 設計、Sonnet 実装中）
- **ビルド環境**：このPCには DreamSDK も KOS も無い（`C:\DreamSDK` なし、WSL の Ubuntu にもなし）。ユーザーの判断で、**別の PC の DreamSDK でビルド・実行**する。
  ユーザーの KallistiOS フォーク（https://github.com/iwa-kasoutuuuuuka/KallistiOS-VisualNovel 、**KOS 2.3.0**）を API の参照に使う。
  G1 バスの排他は `g1_ata_mutex_lock/unlock`（`cdrom.c` は `_g1_ata_sem` で直列化）。
- **設計**：GD-ROM に読み取り系コマンドだけを送り、生バイトと時間を `/pc/` に 4 KB ずつ記録する。純正 GDEMU と NetGD で同じ試験を走らせ、PC で比較（`compare.py`）。
  許可リスト方式（TEST UNIT READY、REQUEST SENSE、REQ_STAT、REQ_MODE、REQ_ERROR、GET_TOC、REQ_SES、GET_SCD、CD_READ、`52 00`）。
  `52 82 n`（イメージ切替）は設定ファイルで明示したときだけ（openMenu と同じ操作なので安全）。それ以外のベンダーコマンド、未知の `0x52` サブコマンド、
  SET_MODE、CD_OPEN、セキュリティ系（0x70/0x71）、セカンダリへの送信は**禁止**。すべての待ちにタイムアウト。
- KOS 部分はここではビルドできないので、純 C の部分（記録の整形、ハッシュ、4 KB 分割の書き出し、許可リスト）と `compare.py` をホストでテストする。

### R20 純正 GDEMU の調査フロー（Opus、ユーザーの依頼）
- **成果物**：`docs/research/stock-gdemu-flow.md`（手順書、Mermaid の流れ図つき）、`docs/research/probe-records/`（記録の置き場）、PLAN の P5.5。
- **流れ**：① 基板の写真（済）→ ② `tools/gdprobe` を別 PC の DreamSDK でビルド → ③ 試験用 SD（`01` メニュー、`02` dcload-ip、
  `03` GDI、`04` 2トラック CDI、`05` 3トラック以上の CDI、`06` CD 音声つき GDI、`07` 空フォルダ）→ ④ BBA で接続 →
  ⑤ `dc_auto` で実行 → ⑥ 記録を回収して `compare.py` で比較 → ⑦ LOG に記録し、`discimg` のテストの期待値やファームに反映。
- **設計上の気づき（Opus）**：dcload-ip 自体が SD 上のディスク（`02`）から起動するので、調べたいイメージへはプローブ自身が
  `52 82 n` で切り替える必要がある。→ プローブに「フォルダ番号の一覧を順に切り替えて調べる」機能を追加するよう Sonnet に依頼した。
  空フォルダ（`07`）への切替で、純正が R18 の欠陥1と同じ状況にどう応答するかも記録できる。
- 基板の中身（配線、FPGA の起動方式）はこの流れでは分からない。G1-2 の導通確認で別に調べる。

### R21 R18 の欠陥の修正（Sonnet 修正、Opus がレビューして1件追加修正）
- **修正（Sonnet）**：
  1. イメージの無い番号フォルダ：`gdi.rs` に `folder_has_image`（`.gdi/.cdi` の有無だけを見る。解析なし、static に触れない）。
     `load_by_name` の経路をたどる処理を `walk_to`・`locate_image` に切り出して共用（重複で約 2.4 KB 増えるのを避けた）。
     `52 82 n` はイメージが無ければ ILLEGAL REQUEST でディスクはそのまま。`52 81` とボタンは `discimg::slot::step_accepted` で
     イメージの無いフォルダを欠番と同じく飛ばす（拒否した番号から先へ進み、番号フォルダの数で打ち切る。k 個飛ばすと k+1 回の走査）。F1 は変更なし。
  2. `mount_named` と `load_media` の最後に `reassert_disc_format()`（リセット時と同じ処理）。失敗時は GD-ROM の値に戻る。
  3. 取り出し中の CD_PLAY は NOT READY（sense 2、エラー 0x20）。CD_SEEK は SD を読まないので変更なし。
  4. `handle_disk_write` は `Stall::Reset` で CMD25 を閉じたあと、完了ステータスを書かずに戻る（`send_data_in` と同じ）。
  5. IDENTIFY のワード 65/66 = 0x0078（120 ns）。
  6. `52 00` の版番号を BCD に（5.20.0 → `00 00 20 05`）。`common/discimg::gdemu::{bcd, version_word}` とテスト。
  7. コメントの修正（VERSION の機能バイト、SRST を KOS のものと書いていた箇所）。
- **Opus のレビューで追加修正**：ボタンの `GAME.CFG` の `next` が空フォルダを指していると、同じく空のドライブ＋ボタン無効になる
  → `folder_has_image` で確かめてから切り替え、イメージが無ければ警告を出して番号順の切替に進む（`button.rs`）。
- **検証（確認済み、Opus）**：discimg 68 / lzma 5 / gamecfg 9 件パス。4E・2E とも警告は従来の 13 件のみ。
  サイズ（text）：4E 153620 → 154040（+420）、2E 113124 → 113568（+444、空き約 17 KB）。
- **スタック（要注意）**：`load_by_name` の中から `walk_to`（0xfc）を呼ぶようになったため、マウント経路の最深部が約 +200 バイト
  （2E で推定 約 5.3 KB / 7.9 KB）。R11 の A-1 と合わせて、実機またはスタック解析での確認が必要。

### R22 `tools/gdprobe` の実装（Sonnet 実装、Opus がレビュー）と実機作業ガイド
- **実装（Sonnet）**：KOS 専用 `main.c`・`gdraw.c`、純 C（ホストテスト済み）`probes.c`・`whitelist.c`・`record.c`・`pcout.c`・`hash.c`（CRC-32）・`cfg.c`、
  `Makefile`・`build.ps1`（`$env:BBA_TOOLS` が必要）・`profiles/gdprobe.ps1`（dc_auto 用）・`gdprobe.cfg.example`、PC 側 `compare.py`、`README_ja.md`。
  設定：`label`、`switch`（既定 off）、`images=3,4,5,6,7`（範囲指定も可）、`return_to`、`switch_timeout_ms`（既定 15000）など。
  切替ループ：`52 82 n` → 20 ms ごとに TEST UNIT READY（失敗時は REQUEST SENSE、変化したときだけ記録）→ READY なら読み取り試験一式、ならなければ記録して次へ。
  記録は `gdprobe_<label>_<日時>.txt`。`identify=on`（0xA1）は既定 off。
- **ホストテスト（Opus が実行して確認）**：C 45061 チェック・`compare.py` 14 件パス。許可リストは禁止コマンド（0x12、0x16、0x20〜0x22、0x70、0x71、0xF9、`52 81`、00/82 以外の `52`）、
  ランダム 30 万 CDB、全オペコードを検査。偽ドライブ相手に UA・遅い再マウント・空フォルダ・応答停止（3回連続の時間切れで打ち切り）を試験。4 KB 以下＋毎回 flush も検査。
- **Opus のレビュー（確認済み）**：`gdraw.c` が書き込むレジスタは FEATURES・バイト数（LBA Mid/High）・COMMAND（0xA0、オプトインの 0xA1）・DATA（CDB）だけで、
  デバイス制御（SRST）やデバイス選択には書かない。すべての送信（切替ループ内の TUR・REQUEST SENSE を含む）が `wl_check` を通る。
- **未検証（KOS 部分は一度もビルドしていない）**：G1 の手順（openMenu の方式＋タイムアウト、バイト数上限 0x0800 を追加）、`g1_ata_mutex_lock` のリンク
  （`g1ata.c` で inline 定義。未定義なら `_g1_ata_sem` に切り替え）、**CD_READ の CDB バイト1 = 0x24 は記憶に基づく値で未確認**（設定 `cdread_flags` で変更可。web 調査で確認中）、
  返るセクタのサイズ（2048 / 2352。記録の `ssz=` で分かる）。
- **実機作業ガイド**：https://claude.ai/artifact/9gr3qLhDo54ME1XmiXuyDN （非公開の Artifact。同じものを `docs/research/user-tasks.html` に置いた）。
  作業1（プローブ）、作業2（導通確認。SAM3U の LQFP-144 のピン番号はデータシート Atmel-6430G の表 4-1 から：SWDIO 7、SWCLK 9、NRST 11、TDI 1、TDO 4、
  PA11 133、PA12 134、ERASE 137、PA23/24/25 = 103/105/106、PB1/PB2 = 55/57、PA20 101、PB18 25、GND 18/52/60/90/126、VDDIO 17/51/85/104/127）、
  作業3（SWD プローブの準備と、読み取りだけの CHIPID 確認）。チェックと記入はブラウザに保存され、「結果をコピー」で Claude に渡せる。
- ユーザーの依頼で、これらの作業に関する事前の web 調査を Sonnet に依頼中（結果は `docs/research/web-prep-user-tasks.md` と次の項目に記録する）。

### R23 並列作業の割り当て（Opus、ユーザーの指示「今できることを各モデルに役割を与えて並列で」）
- 実機なしでできる作業を、担当ファイルが重ならないように分けて同時に進める：
  | モデル | 作業 | 担当ファイル |
  |---|---|---|
  | Sonnet | 調査用 SD の生成ツール `tools/mksdcard`（`03`〜`06` の GDI/CDI を生成、照合用マニフェスト、`compare.py --manifest`） | `tools/mksdcard/`、`tools/gdprobe/compare.py`・`probes.c`、`common/discimg/examples/`、`stock-gdemu-flow.md` |
  | Sonnet | 実機作業の事前 web 調査 | `docs/research/web-prep-user-tasks.md` |
  | Fable | G1：AG16K への移植設計（判断の分岐、ツールフロー、資源見積もり、2E のフラッシュ） | `docs/design/g1-ag16k-port.md` |
  | Fable | `tools/gdprobe` の KOS 部分の静的レビュー（読むだけ） | なし |
  | Sonnet | G3：`GDEMU.ini` への対応 | `gdi.rs`・`ide.rs`・`button.rs`・`common/gamecfg`・INSTALL.md §9 |
  | Sonnet | G2-4：PC 側の送信ツール `netgd-send`（T1） | `tools/netgd-send/` |
  | Haiku | FPGA の古い docstring の修正（生成 Verilog が変わらないことを確認） | `fpga/amaranth/hw/*.py` |
- 成果は届いた順に Opus がレビューし、この LOG に記録してからコミットする。

### R24 実機作業の事前 web 調査（Sonnet、Opus が数値をデータシートで確認）
- **詳細**：`docs/research/web-prep-user-tasks.md`（項目 A〜E、ページへの反映点 20、未解決 10）。
- **要点**：
  - probe-rs の `SAM3U.yaml` に **ATSAM3U2E** がある（一次資料）→ 6.0 では `--chip ATSAM3U2E`（INSTALL.md の `ATSAM3U4E` は v5.5 用）。
  - **CHIPID**：アドレス 0x400E0740。**SAM3U2E = 0x281A0761、SAM3U4E = 0x28100961**（Opus がデータシートの抽出テキストの 20824〜20826 行・49213〜49214 行で確認）。
  - ロック時に probe-rs が何を表示するかの一次資料は無い。データシートでは ICE からのアクセスはすべて遮断される → `probe-rs info --verbose` で DP が見えるかどうかで、ロックか配線不良かを見分ける。
  - debugprobe は CMSIS-DAP v2（WinUSB）なので Windows でドライバ不要。2.2.3 以降を推奨（SWCLK の分周の修正）。
  - **ERASE**：15 kΩ のプルダウン、100 ms 未満の High は無視、220 ms を超えて High で消去（Opus がデータシート 1359 行・13935 行で確認）→ 電源を切った基板への導通確認は安全。
    隣の 136（SHDN）・138（TST。電源投入時に High だと書き込みモード）にプローブを滑らせない。SD カードも抜く。
  - ヘッダの仮説：v5.5 は H1 = SWD 7 ピン、H2 = 3 ピン（GND、PA29、PA31）、H3 = 5 ピン（3.3V、PC28〜31）、H4 = UART 3 ピン。
    調べるピンに JTAGSEL 142、PA29 46、PA31 48、PC28〜31 69〜72 を追加。まず全ヘッダから SWDIO（7）を探す。
  - **CD_READ の CDB バイト1**：Flycast（一次資料）では 0x20・0x24・0x28 が 2048 バイト、0x10 が 2352 バイト、0xE6 が 2340 バイト。
    Linux の `gdrom.c` は 0x20 → gdprobe の既定 0x24 は妥当。同じ FAD を 0x20/0x24/0x28/0x10 で読み比べる試験の追加を提案（後で検討）。
  - **KOS の落とし穴**：`fs_iso9660` の vblank ハンドラが、ディスクの交換を検知すると `cdrom_reinit` を呼ぶ → `52 82` の直後に KOS 自身が GD-ROM にコマンドを出し、
    プローブの直接アクセスとぶつかる恐れ。gdprobe を静的レビュー中の Fable に確認を依頼した。
  - 6.0 クローンの分解記事・ピン配置・ロックの報告は見つからない。Dreamcast-Talk の t=19395・14980・13021 と GBAtemp のスレッドは 403 で読めず。
    公開されている別のオープン実装は上流の OpenGDEMU と iceGDROM（iCE40）だけ。
- **反映**：実機作業ガイド（Artifact 版3、`docs/research/user-tasks.html`）に、`--chip ATSAM3U2E`、CHIPID の期待値と結果の読み方の表、
  `probe-rs info --verbose`、`--connect-under-reset` を使わないこと、導通確認の安全手順（SD を抜く、136・138 に触れない）、追加のピン、JTAGSEL の記入欄を加えた。

### R25 FPGA の古い docstring の修正（Haiku、Opus が確認）
- `fpga/amaranth/hw/OpenGDEMU.py`：MCU 窓の説明を、byte `0x6300_0000〜00FF`（プライマリ）／`0x6300_0100〜01FF`（セカンダリ）、各 128 個の 16 ビットスロットに修正
  （根拠：Quartus の qsf で MCU_ADDR[8:1] = SAM3U A[8:1]、`ide.rs` のセカンダリは +0x80 ワード、`main.rs` の `fpga.add(0x80 + 12)`）。R2 の食い違い1を解消。
- `fpga/amaranth/hw/ide_device.py`：`IDEDevice` の docstring を実装に合わせた（Data レジスタは読み出し FIFO、スロット 9〜11 は FIFO と水位、29〜31 は CDDA）。R2 の食い違い2を解消。
- **確認（Opus）**：差分は docstring のみ。シミュ 30/3/5/5 件パス（Haiku 実行）、生成 Verilog はコミット済みのものと一致（Opus が `git diff --exit-code` で確認）。
- 残り（未修正）：`ide_device.py` 845 行付近の「Layout」コメントがスロット 0〜12 しか挙げず、スロット 12 を「Debug test reads 0xC0DE」としている。`ide.rs` の `read_fifo_depth` のコメント（256 と 1024）。

### R26 `tools/gdprobe` の KOS 部分の静的レビュー（Fable、Opus が要点を確認して一部を修正）
- **最重要（確認済み、修正済み）**：`g1_ata_mutex_unlock()` が `g1_ata_select_device(G1_ATA_MASTER)` を呼び、**毎コマンド後に DEVICE_SELECT（0xA05F7098）へ 0x00 を書いていた**
  （KOS フォーク `g1ata.c:216-222`。Opus が確認）。KOS の cdrom ドライバも openMenu もこの書き込みはしない。→ `cdrom.c:57` の `_g1_ata_sem` を直接 `sem_wait`/`sem_signal` に変更（コミット `2e3ae3f8`）。
- **高（仕様で確認、修正を Sonnet に依頼中）**：`0x03`（REQUEST SENSE）は GD-ROM の SPI 仕様に**存在しない**（表 6.1 は 00h、10h〜16h、20h〜22h、30h、31h、40h のみ。Opus が `spi.txt` 1274 行などで確認）。
  センスは REQ_ERROR（0x13、10 バイト）で取る。純正に「誰も送ったことのないコマンド」を送るところだった。
- **高（推測、修正済み）**：PACKET 直後に前のコマンドの CHECK ビットを誤検出すると CDB を送らず固まる → パケット段階では ERR を見ず DRQ だけを待つ（openMenu と同じ）。
- **中（確認済み、修正済み）**：KOS の `fs_iso9660` の vblank ハンドラはディスクの交換を検知しても `cdrom_reinit` は呼ばない（R24 の懸念は当たらない）。ただし毎フレーム `cdrom_get_status`（BIOS の check drive）を呼ぶ。
  排他は `_g1_ata_sem` で効いている。→ 記録を汚さないよう `KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM)` で cdrom_init と ISO9660 を外した（`main.c`）。KOS は GD-ROM のコマンド割り込みをフックしていない。
- **中（確認済み、修正済み）**：IDENTIFY（0xA1）の応答は GD-ROM では 80 バイト（SPI 表 3.5）→ DRQ が立っている間だけ読む。
- **中（修正を依頼中）**：`profiles/gdprobe.ps1` が `-BbaTools` を渡さない、README が勧める「プリセットのコピー」でパスが壊れる。
- **CD_READ のバイト1（仕様で確認）**：bit5 = Data、bit3-1 = 期待データ型（010 = Mode 1、100 = Mode 2 Form 1）、bit0 = FAD。0x24 は GDI 向けに正しい。CDI は 0x28、任意型は 0x20。
  NetGD の `handle_cd_read` はバイト1を見ずに常に 2048 バイトで返す。
- 正しいと確認：コンパイル・リンクの API、Makefile と build.ps1 の慣習、G1 レジスタのアドレス、PIO データインの手順（複数 DRQ ブロックにも対応）、各 CDB のレイアウト、許可リスト、/pc/ の 4 KB 書き出し。

### R27 G3：`GDEMU.INI` への対応（Sonnet 実装、Opus がビルド・テストを確認）
- `common/gamecfg::ini`（テスト 12 件追加、計 21 件）。`reset_goto=N`：ハードリセット（RSTn のカウンタ）でイメージ N をマウント（無ければ何もしない）。
  `open_time`・`detect_time`（150〜5000 ms）：切替後にその合計の時間 NOT READY を返す（ファイルで指定したときだけ。INI が無ければ従来どおり）。
  `image_tests`・`high_speed`・`read_limit`・未知のキーは読み飛ばしてログを出す。INI はカードを読むたびに読み直す。`GDEMU.CFG` の `image=` は引き続き電源投入時のイメージを決める。
- **確認（Opus）**：gamecfg 21 / discimg 68 / lzma 5 件パス、4E・2E とも警告は従来の 13 件。2E の text 115944（空き約 14.6 KB）。コミット `9cbffeca`。
- **未確認・要検討**：根拠は公式ページの要約メモ（`web-findings-2026-11.md` 2-1）で、原文の引用ではない。切替後の UA は NOT READY の前に1回返しており、本家の順序（NOT READY → MEDIA CHANGE → READY）とは違う可能性がある。
  INI が無いときに本家の既定値（500/250 ms）を当てていない。→ 純正のプローブ記録（切替後の SENSE の並びと時間）で確かめてから合わせる。

### R28 調査用 SD の生成ツール `tools/mksdcard`（Sonnet 実装、Opus がコミット）
- `03`（GDI）・`04`（2トラック CDI、データは LBA 11702）・`05`（音声2本＋データの CDI）・`06`（音声3本の GDI）を決定的に生成。全セクタに画像番号・トラック・LBA のタグと疑似乱数。
  CDI の書き出しは mkdcdisc（https://gitlab.com/simulant/mkdcdisc 、MIT）に項目単位で合わせた。合計 125 MB（`--small` で約 17 MB）。
- 検証：`verify.py` で4つとも NetGD のパーサ（新しい `discimg/examples/inspect.rs`）で読め、マニフェストと一致。`compare.py --manifest` で、イメージファイルなしに期待 CRC を再計算できる。テスト mksdcard 17・compare 17 件。コミット `a1f9a294`。
- **NetGD 側の疑い（新規）**：mkdcdisc は音声が2本以上の CDI で、トラックの `start_lba` を pregap の先頭に置く。NetGD はそれをデータの先頭として扱うので、`05` のトラック2が 150 セクタずれる（R11 の D-5 の「CDI の pregap の扱い」と同じ根）。
- **未確認**：純正 GDEMU が生成した CDI を受け付けるか。Mode 1 の P/Q ECC は独自の参照実装でしか確かめていない（mkdcdisc の libedc とのビルド比較は権限で拒否）。

### R29 GDEMU 6.0 の純正ファームは吸い出せるか（ユーザーの質問、Opus の回答）
- **根拠（データシート、Opus が確認）**：SAM3U のセキュリティビットは GPNVM bit 0（8.2.3.5、20.4.3.6）。有効なときは ICE（JTAG/SWD）と Fast Flash Programming Interface からの
  フラッシュ・SRAM・コアレジスタ・内部周辺へのアクセスがすべて禁止される。解除は ERASE ピンを 1 にしてフラッシュ全体を消去するしかない。
- **結論**：吸い出せるかどうかは、**6.0 の純正がこのビットを立てているか**で決まり、まだ誰も確かめていない（R24：公開情報なし）。
  - 立っていない（作業3の CHIPID が `0x281A0761` で読める）→ SWD でフラッシュ 128 KB を読み出せる見込み。**何かを書き込む前にバックアップを取る**よう実機作業ガイドに追記した（Artifact 版4）。
  - 立っている（CHIPID も読めない）→ 正規の手段では吸い出せない。ERASE で消すと二度と戻らない。
  - 公式の `GDEMU.FW`（SD からの更新ファイル）は公式ハード向けで、暗号化されている可能性が高く、クローンのファームとも限らない。電圧グリッチなどでセキュリティを破る方法は、基板を壊す危険があり勧めない。
  - FPGA（AG16K）の内蔵フラッシュの中身を読み出せるかは不明。
- INSTALL.md や README の「吸い出せない」は v5.5 クローンでの上流の経験に基づく記述で、6.0 では未確認。

### R30 G2-4：PC 側の送信ツール `tools/netgd-send`（Sonnet 実装、Opus がテストを確認）
- 設計書 §7.1 のパッケージ構成。`prepare`（GDI/CDI の検査、8.3 名への変換と `disc.gdi` の書き直し、8 MiB ごとのチェックポイント CRC、`job.ngj`・`manifest.ngm`・`src.txt`）、
  `collect`（Dreamcast 側が書く `result.ngr` を検証。終了コード 0 成功／1 失敗／2 未完了で再開可）、`status`。ファイルはハードリンクで置き、複製しない。
  dc_auto 用プリセット `integrations/dcdevtools/netgd.ps1`（Dreamcast 側アプリ `netgd-recv` は未作成なので ELF は仮のパス）。
- **テスト（Opus が実行）**：42 件パス（約 30 秒、ファイル I/O が遅いため）。プリセットは PowerShell で構文だけ確認、dc_auto では未実行。
- **設計の穴（DESIGN-GAP、12 件。コード中に印あり）**：主なもの ― ファイルは分割せずチェックポイントの境界を「チャンク」とする、PC 側にだけ `manifest.ngc` を追加、
  `src.txt` のパスは `/pc/...`、既定の SD フォルダの決め方、`result.ngr` の行の形式（`NGD:RESUME`・`NGD:FILE`・`NGD:END` などは提案）、
  CDI の末尾の検査は記憶に基づく、設計の `--prepare` フラグをサブコマンドにした。→ Dreamcast 側アプリ（G2-3）を作るときに合わせて確定する。

### R31 `tools/gdprobe` の残りの修正（Sonnet 実装、Opus が確認）
- `0x03`（REQUEST SENSE）を許可リストと送信経路から削除し、センスは REQ_ERROR（0x13、10 バイト：バイト2下位 = sense key、バイト8 = ASC、バイト9 = ASCQ）で取る。
  ウォームアップは `REQ_ERROR_W<i>`、切替ループのポーリングも 0x13。**Opus が `probes.c`・`whitelist.c` に 0x03 が残っていないことを grep で確認。**
- `profiles/gdprobe.ps1`：`-BbaTools $DevkitRoot` を渡す。dc_auto の `-Preset` はフルパスを受け付けるので、コピーの案内を削除。
- README：CD_READ のバイト1（0x24 は仕様で確認、0x20／0x28 の使い分け、`switch=off` で dcload-ip の CDI を読むなら `cdread_flags=0x20`）、
  KOS の初期化フラグ、`_g1_ata_sem` を直接使う理由、バイト数レジスタ、IDENTIFY が 80 バイトであることを反映。
- IP を読む FAD の決め方：設定 `ip_fad` → REQ_SES(2) → GET_TOC の最後の有効な領域の最初のデータトラック → 45150。CDI のセッション境界は TOC に無いので推測であり、複数セッションの CDI では `ip_fad=` の指定を残す。
- **確認（Opus）**：C 47211 チェック・Python 17 件パス、`gdraw.c`・`main.c` の構文チェック OK。
- これで R26 の指摘はすべて対応済み。**純正でプローブを動かしてよい状態**（ただし KOS 部分は未ビルドのまま。初回ビルドと `switch=off` の1回目で確かめる）。

### R32 G1：AG16K への移植設計（Fable、Opus が一部を確認）
- **詳細**：`docs/design/g1-ag16k-port.md`。
- **判断の分岐**（作業2の導通確認で決まる）：A = PA23/24/25・PB1/2 が v5.5 と同じく FPGA へ（パッシブシリアル。`cyclone.rs` を AG16K 用に調整）、最有力／
  A' = 同じ方式で別のピン（`board-v60` で切り替え）／B1 = MCU からのコンフィグ線が無く、FPGA の JTAG がヘッダ（8 ピンが候補）に出ている
  → FPGA の内蔵フラッシュを先に吸い出し、JTAG で NetGD のビットストリームを一度だけ書く／B2 = JTAG も無い → 基板改造なしでは行き止まり／
  C = 判別できない → ERASE の前に、電源投入時の波形、MSEL、JTAG の IDCODE で確かめる。
  A が有力な理由：型番末尾に「M」の無い品は FPGA + DDR だけで内蔵フラッシュが無い可能性がある（二次資料）。外付けフラッシュも無いので、MCU からの起動になる。
  純正の FPGA ビットストリームを流用する案は不可（レジスタ配置が不明、A の場合は MCU のファームの中にあって ERASE で消える）。
- **資源の見積もり**（Yosys 0.71、YoWASP。venv の amaranth-yosys は機能が削られていて使えなかった）：LUT4 2,811／FF 1,041 → AG16K（16,624 LE）の 17〜23 %。
  メモリ 約 14 M9K／56（約 20 %）、PLL 1／4、I/O 66／169。**容量は問題ない**。
  **問題はメモリの推論**：5つの FIFO がすべて非同期読み出しで、オープンな Yosys は M9K に割り当てず、LUT/FF で約 7 倍に膨らむ。Quartus は自動で直すが、Supra の `synth_agm` が直すかは不明。
- `core_pll` は出力が使われておらず不要。移植が要るのは `Audio_PLL`（11.2896 MHz ×3）だけ。AG16K の PLL のプリミティブ名は未確定。
- **2E のフラッシュ**（作業中の作業ツリーで計測）：コード 64,052 + `.flash1`（LZMA の Cyclone ビットストリーム）49,632 = 113,684 / 131,072。埋め込めるビットストリームの上限は約 67 KB。
  AG16K の非圧縮ビットストリームは 552,366 バイト（rodinia のサンプル）、NetGD の設計を LZMA で圧縮すると 55〜75 KB と見積もり → 境界線上。Supra で一度ビルドすれば（基板なしで）分かる。
  パッシブシリアルのビット数は今の約 7.5 倍になり、起動時間（ドライブが応答しない時間）が延びる。
- **リスク**：BGA のピン配置（約 66 信号）が不明、ERASE の不可逆性（2枚目の基板の用意と、先に純正のプローブ記録を取ることを推奨）、Supra の入手とライセンス、FIFO のメモリ推論、フラッシュ容量、起動時間。
- **Opus が確認した食い違い**：上流の `docs/PCB.md` は FPGA の 48 MHz を PA28（PWMH0）としているが、ファームは PCK0 を **PA21** に出している（`embassy-atsam3/src/lib.rs:160-162`、
  `clocks.rs:95`「PCK0 drives the FPGA's CLK_48_MHz pin」、Quartus では FPGA の PIN_91）。→ 実機作業ガイドの導通確認に PA21（102 番）と PA28（45 番）を追加した（Artifact 版6）。
- 未レビュー：2E の単一フラッシュプレーンでの `fwupdate` / `fwupdater` の動作。

### R33 純正ファームの吸い出しツール `tools/fwbackup` の方針（Opus 設計、Sonnet 実装中）
- **ユーザーの希望**：吸い出せるならバックアップとして保存したい。
- **設計**：PC 側の Python スクリプト。probe-rs（Pico の debugprobe 経由の SWD）を使う。
  `check`（CHIPID・EXID を読み、ロックなし 2E／ロックなし別型番／ロックまたはアクセス不可／応答なし に分類）、
  `dump`（ロックなしのときだけ、フラッシュ 128 KB = 0x80000〜0x9FFFF を2回読んで一致を確認し、`.bin`・SHA-256・JSON を保存。上書きしない）、
  `inspect`（ベクタテーブルの妥当性、空領域、文字列の数など）。
- **安全**：probe-rs のサブコマンドは `list`・`info`・`read` だけを許可するラッパーを通す（`download`・`erase`・`reset`・`--connect-under-reset` などは拒否、テストで確認）。
  `probe-rs read` がコアを止めるかどうかを実装前に一次資料で確認する。
- **法的な扱い**：吸い出したファームは元のメーカーの著作物。個人のバックアップとして非公開で保管し、コミットもアップロードもしない（`.gitignore` で除外）。NetGD はその中身を使わない。
- 実装後に Fable が安全面をレビューする。

### R34 実機なしで進める作業の並列割り当て（Opus、ユーザーの指示「全部、各モデルに役割を与えて並列で」）
| # | モデル | 作業 | 担当ファイル |
|---|---|---|---|
| 1 | Sonnet | KOS のビルドを GitHub Actions で（プローブと `netgd-recv` のコンパイル確認） | `.github/workflows/kos.yaml` |
| 2 | Sonnet | G2-3：Dreamcast 側の受信アプリ `netgd-recv`（FatFs、チェックポイント、電源断のホストテスト） | `tools/netgd-recv/` |
| 3 | Fable | G1：FIFO をブロック RAM に乗る形に。**v5.5 の Verilog はバイト一致を保ち**、AG16K 向けは `--target ag16k` で別に生成 | `fpga/amaranth/` |
| 4 | Sonnet | CDI の pregap の修正（R28）。D-1（セッション2）は純正データ待ちなので触らない | `common/discimg` の CDI、ファームの `cdi.rs`・`gdi.rs` の CDI 部分 |
| 5 | Sonnet | G2 推奨 F6〜F8（書き込みセッション、MBR 保護、書き込みデータの FNV-1a）と F13 の機能ビット | `ide.rs`・`sdcard.rs`・`common/discimg` の新モジュール |
| 6 | Fable | 2E での自己更新（`0xF9`）の安全性レビュー（読むだけ） | なし |
| 7 | Haiku | クレート名 `opengdemu` → `netgd` の改名、古いコメントの修正 | **ほかの作業の後**（ほぼ全ファイルに触るため） |
- 吸い出しツール `tools/fwbackup`（Sonnet、R33）も並行して実行中。
- 判断：#3 で v5.5 の Verilog を変えないのは、この PC に Quartus が無く、コミット済みの Cyclone II のビットストリームを作り直せないため。

### R35 KOS ビルドの CI が初回で成功（Sonnet 作成、Opus が push して結果を確認）
- `.github/workflows/kos.yaml`・`tools/ci/kos-build.sh`：KallistiOS プロジェクトの CI が公開する `pcercuei/dreamcast-toolchain:13.4.0`（ダイジェスト固定）と、
  ユーザーの KOS 2.3.0 フォーク（コミット `c957c5ab` に固定）で、`tools/*/Makefile` のうち KOS のものをすべてビルド。KOS 本体はキャッシュ。
- **初回の実行（run 44679084287）が成功**：`gdprobe.elf` がコンパイラの警告なしでリンクまで通った（Opus がログで確認）。成果物 `dreamcast-elfs`（約 1 MB）。
  → **プローブの KOS 部分が初めて実際にコンパイルされた**（それまでは構文チェックだけ）。
- 注意：CI 版の ELF は PC 側の保存先が `/pc/ci` に固定 → dc-tool-ip を動かすドライブの `\ci\` に `gdprobe.cfg` を置く。実機作業ガイド（Artifact 版8）に追記。

### R36 CDI の pregap の修正（Sonnet、Opus がテストを確認）／ R28 の訂正
- **R28 の訂正**：「`05` のトラック2が 150 セクタずれる」という疑いは**誤り**。pregap が 150 のとき、データの先頭は記述子の `start_lba` そのものになり、NetGD の旧実装でも正しかった。
- **実際の不具合**：記述子の `start_lba` は pregap の先頭（mkdcdisc の `cd_track_start_lba`、Flycast `cdi.cpp` のトラック FAD = start_lba + pregap）。
  NetGD はそれをデータの先頭として扱っていたので、**pregap が 150 以外のトラック**（DiscJuggler 製の CDI で後ろのトラックが pregap 0 など）を `150 - pregap` セクタ遅れて報告していた。
  ファイル上の先頭データの位置は元から正しかった。
- **修正**：`common/discimg/src/cdi.rs` でデータの LBA = `start_lba + pregap - 150`（飽和演算）。ファームは `discimg` の結果をそのまま使うので自動的に追従。
  mksdcard のイメージ（全トラック pregap 150）は変化なし（`verify.py` OK）。変わった出力はテストの pregap 0 のトラックだけ（3150 → 3000）。
  オラクルの比較は、この規則で写した `start_lba` 以外を引き続き完全一致で比較。テスト 3 件追加、discimg 87 件パス（Opus が実行）。コミット済み。
- 触っていない：REQ_SES のセッション2（D-1）、lead-out の式（D-5。純正データ待ち）。mkdcdisc は 302 セクタ未満の音声トラックをファイル上でだけ詰めるので、後ろのトラックのオフセットがずれうる（mksdcard は常に 302 以上なので影響なし）。

### R37 2E での自己更新（`0xF9`）の安全性レビュー（Fable、読むだけ）
- **結論**：書き込みの仕組みは 2E でも正しく動く見込み（SRAM1 は 2E にも 0x20080000 から 16 KB、EEFC0、EWP コマンド、更新プログラムはフラッシュ上のコードやデータに触れない ― 逆アセンブルで確認）。
  **ただし復旧経路が無く、失敗すると SWD が必要**（4E も同じ）。セキュリティビットやロックを立てる経路は無いので、SWD があれば必ず戻せる。
- **指摘**：S1 原子的でない（ベクタテーブルから上書きし、CRC は最後。電源断・ホストの中断・起動しないイメージで SWD 行き）／S2 イメージが基板用か確かめない（4E 用を 2E に書いても CRC が合えば「成功」。2E でもプレーン1宛てを受け付ける）／
  S3 検証前でもリセットできる／S4 エラッタ 46.1.1.3（書き込み中は FWS=6）を守っていない／S5 エラー後の再試行で FIFO の残りと FSR の読み捨て／S6 2E でも起動時に存在しない EFC1 に書いている（推測）／S7 コメントの誤り（SAM3U の IAP は文書化されている）。
- **提案**：A = すぐ入れられる対策（型番 CHIPID の照合、ベクタの検査、検証後のみリセット、FWS=6、FIFO と FSR の処理）。
  B（推奨）= 先頭に常駐ブート領域（ベクタ、クロック、LZMA、PS ローダ、ビットストリーム、更新プログラム、アプリの CRC 検査）を置いてロックビットで保護。2E で約 12 KB の余裕が残る見込み。
  ただし AG16K のビットストリームが 55〜75 KB になると入らない（上限 約 60 KB）。C = A/B の2面持ちは 2E では不可能（4E なら GPNVM2 で可能）。
- **追加の発見**：更新イメージを作って送るホスト側ツールがリポジトリに無く、イメージ形式（"OGFW"）も未定義。
- **判断（Opus）**：対策 A を入れるまで、**2E で `0xF9` による更新は使わない**（PLAN に登録）。B は G1 のビットストリームの大きさが分かってから決める。

### R38 G2 推奨 F6〜F8 と F13 の機能ビット（Sonnet 実装、Opus がテスト・ビルドを確認）
- `common/discimg::wsession`（状態遷移、保護範囲、FNV-1a、STATUS の符号化、パーティション開始の解析。テスト 16 件）、`fat.rs` の `partition_start`、`ide.rs` の配線。
- **コマンド**（プライマリへの `0xE0`）：6 BEGIN（`packet[2..6]="NGWS"`。LBA 0 が読めなければ拒否）／7 END（`packet[2]` = 0 空のまま＋UA、1 `load_media`、2 MOUNT_NAME で指定した名前）／
  8 STATUS（48 バイト：`"NGST"`、フラグ、受理セクタ数、失敗コマンド数、最後の書き込みの LBA・セクタ数・FNV-1a、保護境界）。
- F7：セッション中は第1パーティションより前（境界をまたぐものも）への書き込みを ABRT。F8：書き込みコマンドごとに FIFO から取り出した 512 バイトブロックの FNV-1a（F4 の分割をまたいで1つの値）。
- セッション中は START STOP UNIT のロード、IMAGE_CTL MOUNT、`0x52`、`0xF9` を拒否。ハードリセット（RSTn）でセッションを終えて再マウント、SRST では終えない。F13：機能バイト 0x07。
- **DESIGN-GAP**：二重 BEGIN は再開扱い、END だけは ILLEGAL REQUEST、名前なしの END 2 は 1 と同じ、LBA 0 が読めないと BEGIN を拒否、END 0 でも UA、タイムアウトなし など（`ide.rs` にコメント）。
  → 受信アプリ（`netgd-recv`、実装中）の Sonnet に形式を伝えた。
- **確認（Opus）**：discimg 87・gamecfg 21・lzma 5 件パス、4E・2E とも警告は従来の 13 件。2E の text 117,008（空き 約 13 KB）。IDE のホットパスのフレームは不変。

### R39 G1：FIFO をブロック RAM に乗る形に（Fable 実装、Opus が確認）
- `fpga/amaranth/hw/fifo.py`：`SyncReadFIFO`（登録読み出しのメモリ上の先読み FIFO。読み出しアドレスを1サイクル前に決め、同じアドレスへの書き込みは 17 ビットのバイパスで補う）と `make_fifo`。
  `--target cyclone2`（既定）は従来の `ResetInserter(SyncFIFO)` をそのまま、`--target ag16k` は `SyncReadFIFO`。AG16K 向けは `out/OpenGDEMUCore_ag16k.v` に出力。
- **確認（Opus）**：既定（v5.5）の Verilog はコミット済みのものと**バイト一致**、ag16k の生成は決定的、ag16k の `test_top`・`test_timing` がパス。
- **Fable の検証**：両ターゲットで 30/3/5/5 件パス。`test_fifo.py`（10 件）で旧 FIFO と1サイクル単位の一致（7 種類の深さで 2〜6 万サイクルのランダム試験、コア全体を2つ並べて 6 万サイクル×3）。
  バイパスを外すと即座に失敗することも確認（ミューテーション試験）。
- **資源**（YoWASP Yosys 0.71、Cyclone IV の規則）：LUT 97,839 → **2,821**（AG16K の 17 %）、FF 103,924 → **1,097**、ブロック RAM 0/5 → **5/5（14 M9K、25 %）**。
  代償は FF +85、LUT 約 +170。Yosys の M9K の techmap が途中で止まるため、その段だけ飛ばして集計した（スクリプトはスクラッチパッド）。
- **残るリスク**：AGM の `synth_agm` で同じように推論されるかは未確認（初回の Supra で `alta_bram9k` が 14 個あるか見る）、メモリの初期化、タイミング未解析。
- CI（`build.yaml`）に ag16k のシミュ、`test_fifo.py`、ag16k の Verilog 一致検査を追加。

### R40 吸い出しツール `tools/fwbackup` の実装と安全レビュー（Sonnet 実装、Fable レビュー、修正を Sonnet に依頼中）
- **実装**：`check`（CIDR/EXID で分類、終了コードで区別）、`dump`（2E かつロックなしのときだけ、4 KB × 32 チャンクを2回読み、食い違いは再読して多数決、上書きしない、`.bin`・`.sha256`・`.json`）、
  `inspect`（ベクタ、空ページ、文字列の数など）。probe-rs は `list`・`info`・`read` だけを許可するラッパー経由、`PROBE_RS_*` の環境変数を除去。テスト 37 件。
- **Fable のレビュー（probe-rs v0.32.0 と master のソースで確認）**：
  - **消去・書き込み・GPNVM・リセットに至る経路は無い**：`--connect-under-reset` なしの接続はリセットを出さない、SAM3U にはベンダー独自の unlock／消去シーケンスが無い、`read` はフラッシュアルゴリズムを走らせない、`list` はターゲットに触れない。
  - **高**：probe-rs はカレント・実行ファイルの場所・ホームの `.probe-rs.{toml,json,yaml,yml}` を読み、`[presets.default]` があると勝手にオプションを足す（環境変数の除去では防げない）。
  - **中**：「read はコアを止めない」は誤り。接続のたびに数 ms の halt が2回（`Session::new` → `clear_all_hw_breakpoints`）、再開時に1命令ステップ。dump 全体で約 260 回。リセット・フラッシュ・EEFC・RAM への書き込みは無い。
    → Dreamcast は BIOS メニューなどディスクアクセスの無い状態で実行する。
  - **中**：非 verbose の `info` へのフォールバックは自動検出の接続になる／probe-rs の版を固定していない／ロックされた SAM3U は DP ごと応答せず「応答なし」に見える可能性。
  - **低**：テスト用の JSON 形式のコマンド指定、値の検証の甘さ、書き込み途中の失敗で完成名のファイルが残りうる、など。
  - **判定**：`check` は条件付き GO、`dump` は指摘1〜3を直してから。条件 ― probe-rs は 0.32.0 ちょうど、設定ファイルが無いこと、配線は SWDIO/SWCLK/GND の3本だけ、BIOS メニューで実行。
  - 排除できないリスク：純正ファームがデバッガの接続を検知して自分でロックや消去をする作りなら、どの SWD ツールでも防げない（そういう証拠は無い）。
- 指摘1〜10 の修正を Sonnet に依頼した。修正が終わるまで fwbackup は使わない。

### R41 同じ製品の写真（ユーザーが共有、Opus が読解）
- ユーザーが使っているのと同じ GDEMU 6.0 の写真。U1：Atmel ATSAM3U2E AU A（2527、2527D7K）。U2：AGM **AG16KDDF256**、2行目 `EP6669-1`、日付コード `1921`（R6 の「PP6669」は誤読の可能性）。
- **U2 の型番末尾に「M」は無い** → G1 設計（R32）の「M の無い品は内蔵フラッシュを持たない可能性」と、外付けフラッシュが無いこと（R6）から、
  **MCU が FPGA をパッシブシリアルで起動する方式（分岐 A）がさらに有力**。確定は作業2の導通確認（PA23/24/25・PB1/2 が U2 の方へ向かうか）。
- ヘッダの配置（MCU 横 3 ピン、下辺 5 ピン、SD 横の縦 8 ピン、右上 2 ピン）、ボタン、LED（D1）の位置も手元の基板と同じ。
- 画像ファイルはリポジトリに保存していない（会話内のみ）。基板メモ `docs/boards/gdemu60/README.md` のチェックリストを更新した。

### R42 SWD プローブに ESP32 は使えるか（ユーザーの質問、Opus が回答）
- **調べたこと**（web-fetch、各 README）：windowsair/wireless-esp8266-dap は ESP8266/ESP32/ESP32-C3/ESP32-S3 で CMSIS-DAP（SWD/JTAG）を提供するが、**PC との接続は Wi-Fi のみ**（USBIP で仮想 USB、または Keil 用の elaphureLink）。
  OpenOCD・pyOCD・Keil は対応と明記、**probe-rs は記載なし**。Espressif の esp-usb-bridge は ESP32-S2/S3 の本体 USB で CMSIS-DAP（バルク転送のみ）の SWD を提供（Espressif 以外のチップでの SWD は README で明言なし）。
- **ユーザーの手持ち**（写真）：無印の **ESP32**（「ESP-32」モジュール、30 ピン DevKit、USB-シリアル変換チップ経由、裏面「ESP32 ESP32S 30P Expansion board」）。ほかに SPI の microSD モジュール。
- **判断**：無印 ESP32 は本体に USB が無く esp-usb-bridge が使えない。残る wireless-esp8266-dap は無線経由で probe-rs 非対応、fwbackup の安全レビュー（probe-rs 0.32.0 ＋ USB の CMSIS-DAP）の範囲外 → **使わない**。
  **Raspberry Pi Pico（または Pico 2、公式 Debug Probe）を用意する**。ESP32-S3/S2 なら esp-usb-bridge で使える見込みはある。

### R43 `tools/fwbackup` の安全修正（Sonnet、Opus がテストを確認）→ 使用可
- R40 の指摘 1〜10 をすべて反映：probe-rs の設定ファイル（`.probe-rs.{toml,json,yaml,yml}`、カレント・ホーム・%USERPROFILE%・実行ファイルの場所）があれば何も起動せずに拒否し、probe-rs は空の一時ディレクトリをカレントにして起動／
  「read は接続ごとに数 ms halt する」と正しく記述（BIOS メニューで実行）／古い probe-rs 向けの自動検出フォールバックを削除／**probe-rs は 0.32.0 ちょうどだけ許可**（上書き手段なし）／
  「応答なし」でもロックの可能性があると明記／テスト用の JSON 形式は `FWBACKUP_TEST_WRAPPER=1` のときだけ／値の検証を厳格化／`.bin` は `.part` に書いて fsync・再ハッシュしてから改名（上書きしない）／
  全プローブが使用不可なら NO_PROBE、`--chunk` の事前検証、2E の別リビジョンは別表示（dump は拒否）、JSON に実際のプローブを記録。README に条件（0.32.0、設定ファイルなし、3本の配線、BIOS メニュー、改名しない、クラウド同期フォルダに置かない、法的助言ではない、ロックを破らない、GPNVM などは含まない、`download`・`erase`・`reset` を手で使わない）。
- **確認（Opus）**：テスト 59 件パス、`.gitignore` が `.bin`・`.part`・`gdemu60_flash_*` を除外することを `git check-ignore` で確認。
- これで **fwbackup は使用可**（`check` → ロックなし 2E なら `dump`）。実機と実物の probe-rs では未検証。

### R44 今日の残り作業の割り当てと、Pico の配線をガイドに追加（Opus）
- 割り当て：Sonnet = 自己更新（`0xF9`）の安全対策 A と更新イメージのツール `tools/fwimage`／Fable = GDEMU.INI・CDI 修正・F6〜F8 のデバッグ（読むだけ）／
  Haiku = README と資料の索引を新しいツールに合わせる、`ide_device.py` の古いコメント／Opus = Pico の配線。改名（#7）は `mcu/` を触る作業と `netgd-recv` の後。
- **Pico の配線**（実機作業ガイド 版10、`INSTALL.md` §3 と同じ）：GP2（物理ピン4）= SWCLK → SAM3U 9 番、GP3（物理ピン5）= SWDIO → SAM3U 7 番、GND（物理ピン3 など）→ ヘッダの GND。
  3V3・VSYS・VBUS はつながない（電源は Dreamcast から）。**6.0 のヘッダは穴だけでピンが無い** → ピンヘッダのはんだ付けを推奨。信号は双方 3.3 V。
- ガイドの作業3に `fwbackup` の手順（`check` → ロックなし 2E なら `dump` → `inspect`）と条件を追加。

### R45 GDEMU.INI・CDI 修正・F6〜F8 のデバッグ（Fable、読むだけ）
- 重大な欠陥なし。中〜低 9 件（テスト・ビルドは HEAD の別作業ツリーで確認、4E・2E とも成功）：
  1. **（中）open/detect の NOT READY の窓が TUR・CD_PLAY・CD_READ にしか効かない**。GET_TOC・REQ_SES・GET_SCD・REQ_STAT は通り、SECNR も STANDBY のまま。UA は窓の前に1回だけ、CD_READ の経路はセンスを設定せず、
     REQ_ERROR（0x13）は常にゼロ。窓が付くのは `mount_named` 経由だけで、`swap_media`／`load_media` 経由は窓なし。→ openMenu の `cdrom_reinit` が窓の中で OK になり、直後の CD_READ が失敗しうる（INI にキーがあるときだけ）。
  2. **（中）GDEMU.INI の読み込み**：512 バイトで黙って切れる（値の途中で切れると `reset_goto=12` が 1 になる）、UTF-8 BOM で1行目が未知キー、**Shift-JIS のコメント以降が全部捨てられる**、CR だけの改行も不可（すべてテストで確認）。
  3. （中〜低）`reset_goto` と END 2 のマウントが古い INI を使う（`mount_named` 経路は INI を読み直さない）。
  4. （低〜中）END 2 が `0x52` の残した古い `MOUNT_NAME` をマウントしうる（使った後も BEGIN でも消さない）。
  5. （低）CDI：`start_lba + pregap < 150` のとき LBA だけ 0 に張り付き、ファイル位置がずれる（壊れた／特殊なイメージのみ）。
  6. （低）F8/STATUS：`write_begin` より前で拒否された書き込みが記録されず、STATUS が直前の成功を返す。
  7. （低）ハードリセットで再マウントしない経路では `READY_AT` が残り、起動中の BIOS に NOT READY が返り続けうる。
  8. （記録の訂正）R36 の「lead-out は変更なし」は不正確：`start_lba` の意味が変わったので、最終トラックの pregap が 150 以外だと lead-out と REQ_SES(0) が `150 - pregap` だけ前に動く。Flycast との関係は pregap 150 のときと同じ（+1）で、方向としては改善。
  9. （低）保護境界は MBR のエントリ 0 を無条件に信じる（GPT の保護 MBR では守れない）→ 種別 0xEE なら BEGIN を拒否。
- **判断（Opus）**：1 は、純正のプローブ記録（切替後の SENSE の並びと時間）が取れるまで**窓を既定で無効にする**（INI の値は読むが適用しない）。中途半端に効くより安全。
  2〜7・9 は Sonnet に修正させる（`ide.rs` の自己更新部分を編集中の作業が終わってから）。8 は LOG の訂正のみ。

### R46 自己更新の安全対策 A と更新イメージのツール `tools/fwimage`（Sonnet 実装、Opus がテスト・ビルドを確認）
- **OGFW 形式 v2**（`tools/fwimage/FORMAT.md`）：512 バイトのヘッダ（magic、形式 2、種別、**対象の CHIPID**、宛先、長さ、ペイロード CRC32、版、ヘッダ CRC32）＋ペイロード。2E はコード1つ（0x80000）、4E はコード＋ビットストリーム（0x100000）。
- **対策 A**：CHIPID の照合（違えば BadTarget）、4E 以外のプレーン1は BadDest／先頭 256 バイトを RAM に受けてベクタを検査してから書き始め、**ページ0は最後**（残りの CRC を確かめてから書く）／
  リセットは検証が通った後だけ（強制リセットは別の鍵）／書き込み中 FWS=6（エラッタ）、EFC1 は 4E のときだけ／エラー時に FIFO を空読み、FCR の前に FSR を読み捨て、GLB でロックを確認。
  `embassy-atsam3` に `sam3u2e` feature を追加して 2E では EFC1 に触れない。更新プログラムは 888 → 2,188 バイト（RAM 上のみで動くことを逆アセンブルで確認）。2E の text 118,304（空き 約 13 KB）。
- **確認（Opus）**：discimg 87・gamecfg 21・lzma 5、fwupdater の純粋ロジック 5、`fwimage` 17 件（実際の 4E・2E の ELF を使用）パス。4E・2E とも警告は従来の 13 件。
- **残る窓**：転送中（ページ1以降を消してからページ0を書き直すまで）の電源断、ページ0の書き込みの数 ms、中断した転送、強制リセット。解消には対策 B（ロックで守る常駐ブート領域）が必要。
  レジスタを叩く状態遷移そのものにはホストテストが無い。BBA 経由の送信側は未作成（`iter_images()` が将来の送信側の入口）。

### R47 追加の並列割り当て（Opus、ユーザーの指示「他に進められることがあれば役割を与えて」）
| モデル | 作業 | 担当ファイル |
|---|---|---|
| Sonnet | BBA 経由のファーム更新アプリ `netgd-fwupd`（`fwimage` の OGFW を `0xF9` でセカンダリへ送る KOS アプリ、偽デバイスでホストテスト） | `tools/netgd-fwupd/` |
| Sonnet | プローブに CD_READ の読み比べ試験（CDB バイト1 = 0x20/0x24/0x28/0x10、R24 の提案） | `tools/gdprobe/` |
| Fable | AG16K のコンフィグ方式（パッシブシリアル）の詳細調査と `cyclone.rs` の変更設計 | `docs/research/ag16k-config.md` |
| Haiku | CI に Python ツールのテスト（mksdcard・netgd-send・fwbackup・fwimage・netgd-recv）と fwupdater のホストテストを追加 | `.github/workflows/build.yaml` |
- 並行して：Sonnet = R45 の修正（`ide.rs`・`gdi.rs`・`gamecfg`・`discimg`）、Fable = `netgd-recv` のレビュー、Opus = `netgd-recv` のテストの再実行とコミット。
- 改名（`opengdemu` → `netgd`）は `mcu/` を触る作業がすべて終わってから。

### R48 `tools/netgd-recv` の実装（Sonnet）とレビュー（Fable）
- **実装**：KOS アプリ（`main.c`・`plat_kos.c`・`dev_kos.c`・`fwctl.c`）＋ホストでテストできる中核（`ngblk`・`ngfs`・`recv_core`・`xport_pc`・`manifest`・`crc32`・`diskio`）、FatFs R0.15b を同梱（ライセンス保持）。
  F6 のセッションを開いて連続領域に書き、書き込みごとに STATUS の FNV-1a と照合（不一致は最大3回書き直し）、8 MiB ごとのチェックポイント、最後に1セクタの改名で公開、セッションを閉じて再マウント。
  ホストテスト 14 件（**Opus が再実行してパス**）：通常の書き込み（高速・低速の両経路）、既存・保護フォルダ、ENOSPC でカードが1バイトも変わらない、断片化、ビット化けの書き直し、中断と再開、
  **全書き込み位置での電源断**（新旧どちらかの完全なイメージしか見えず、FAT も壊れない）。逸脱 15 件は README に列挙。
- **Fable のレビュー**：**FAT やイメージを壊す欠陥はなし。捨ててよい SD カードと caps=7 のファームなら初回の実機試験は GO**。
  1. （中）**前回の実行で残った UA に VERSION が食われ、2回に1回「NetGD ではない」と誤判定**（`0xE0` は UA の除外対象でない）。END 2 失敗後の `MOUNT 0xFF` の保険も同じ理由で効かない → CHECK でセンスキー 6 なら1回だけ再送。
  2. （中）**BEGIN 後のエラー経路（FAT32 でない等）で END を出さず**、取り出し・ボタン無効のまま戻る。
  3. （中）`delete`・`verify`・`finish mount` の引数を検証せず、`/01`・`01.`・`01 ` などで保護フォルダの判定をすり抜けられる（FatFs は末尾の空白と `.` を落とす）。
  4. （中、推測）FAT・ディレクトリの**読み込み時**のビット化けは検出されない（書き込み側の FNV は「化けたとおりに書けた」と判定）→ 1セクタ読みは2回読んで一致確認。
  5. （中〜低）確保中の電源断でクラスタが漏れ、FSInfo の空き数が過大になる → `FF_FS_NOFSINFO=1` か、README に chkdsk の案内。
  6. （低〜中）KOS の g1ata は PIO の書き込みエラーを返さない → STATUS の照合に頼るので、`FW_CAP_SESSION | FW_CAP_CHECKSUM` が無いファームでは書かずに止める。
  7. （低）`atapi()` の後で SLAVE を選ぶと、ファームが無応答のとき無限待ちになりうる → その行は不要（unlock が MASTER を選ぶ）。
  8. （低）ウォッチドッグの 64 ビット値の読み取りが非アトミック。9.（低）読み戻し中は中断確認も進捗も無い。10.（低）直接書きの前提（クラスタ範囲・連続性）を検査していない。11.（低）その他（`list` の打ち切り、96 文字超の名前、記述子名との衝突、容量の +1、DMA の自動フォールバックなし）。
  - 実機で見る点：KOS の PIO 書き込みはセクタ間で BSY しか待たず、FIFO があふれうる → `fnv_mismatches` を必ず確認。
- **対応**：1〜11 を Sonnet に修正させる（`tools/netgd-recv` のみ）。

### R49 AG16K のコンフィグ方式の調査（Fable）
- **詳細**：`docs/research/ag16k-config.md`。
- **要点**：
  1. **「M」の無い AG16KDDF256 は FPGA ＋ 積層 DDR だけで、内蔵フラッシュは無い**（AGM の DDF256 マニュアル、一次資料。ただし「フラッシュなし」と明記した一文は無い）。AS は外付け SPI フラッシュ前提で、基板には無い
     → 分岐 B1 はほぼ消え、**分岐 A（MCU がパッシブシリアルで起動）がほぼ確実**。MCU が JTAG で起動する A'' もありうる。
  2. モードは MSEL1 だけで選ぶ（0 = PS、1 = AS。JTAG はどちらでも可）。
  3. コンフィグ用ボール（マニュアルのボール配置図から目視）：DCLK=G1、DATA0=G2、NCONFIG=H3、NSTATUS=F3、CONF_DONE=F16、MSEL1=F15、TDI/TCK/TMS/TDO=H1/H2/J1/J2。nCE・INIT_DONE は無い。
     → **`g1-ag16k-port.md` §2-4 の推定（SDF256 / EP4CE15F17 の配置）は DDF256 には当てはまらない**（訂正）。資料は CONFIDENTIAL の透かし入りなので対応表だけを記録。
  4. プルアップ：NCONFIG 10 kΩ、NSTATUS 10 kΩ、CONF_DONE 1 kΩ。I/O バンク 4 つ（3.3/2.5/1.8 V）、DDR 用に 2.5 V と 1.25 V。
  5. PS で流すのは `.bin` か `.rbf`（`.rbf` は各バイトのビット順を逆にしたもの、一次資料）。線上は `.bin` の MSB 先頭＝`.rbf` の LSB 先頭と推測 → 今の LSB 先頭のローダーで `.rbf` をそのまま流せる見込み（外れても CONF_DONE が上がらないだけ）。
  6. **AG16K は圧縮（LZW）ビットストリームを PS で受け付ける**（一次資料）。NetGD の設計の圧縮後サイズは Supra でビルドするまで不明。LZW 済みは LZMA でほとんど縮まないので、フラッシュの大きさと読み込み時間はトレードオフ。
  7. **PS のタイミング表・波形・CONF_DONE 後のクロック数は AGM の資料に無い**。Cyclone IV E の値（記憶に基づく）に 10 倍以上の余裕を持たせて始め、実装前に CYIV-51008 で確認する。
  8. 読み込み時間の見積もり（552 KB = 4,418,928 ビット、MCU 96 MHz）：今のループで 2.2〜3.3 秒、NOP を除けば 0.7〜1.2 秒、1ビットあたりポート書き込み2回なら 0.5〜0.9 秒。
  9. ローダーの変更設計（§6）：`PsProfile`（ビット順、タイムアウト、CONF_DONE 後に 64 クロック、パディングの上限）、`panic!` をやめて `Result` と最大3回の再試行、`build.rs` でボードごとに `.rbf` を選ぶ。
- **Opus の注記**：Fable が最も安価な確認として挙げた「F15（MSEL1）が GND か」は、**BGA の下のボールなのでテスターでは直接当てられない**（近くにビアが出ていれば可能）。
  現実的な確認は、作業2の導通確認で MCU の PA24/PA23/PA25/PB2/PB1 が FPGA の方へ伸びているかを見ること。決め手は、純正の電源投入時の DCLK/DATA0 をロジアナで見ること（ビット数・ビット順・追加クロック・読み込み時間が全部分かる）。
  AG16K のオープンな JTAG ツールや、AGM 用の MCU からの PS ローダーの公開例は見つからなかった。

### R50 CI の拡充と、Linux で初めて分かった不具合（Opus）
- `build.yaml` に `tools-host` ジョブ（mksdcard・netgd-send・fwbackup・fwimage・netgd-recv のホストテスト）と fwupdater のホストテストを追加（Haiku）、プローブに CD_READ の読み比べ試験を追加（Sonnet）。
- **初回の実行（run 44685118507）**：ファーム・ホストテスト・gdprobe・FPGA シミュ・fwbackup・fwimage・mksdcard は成功。**失敗が2つ**：
  - `netgd-send`：UNC パスのテストは Windows でしか成り立たない → Windows のときだけ試すよう修正（Opus、`5f4e02d8`）。
  - `netgd-recv`：ホストテストのコードが Windows 専用（`direct.h`）で、`size_t` のヘッダも不足 → Linux でビルドできない。`netgd-recv` の修正を担当している Sonnet に追加で依頼。
- **KOS ビルドの CI も失敗**（run 44684499681）：`netgd-recv` の Makefile の文字列の `-D` 定義の引用符が崩れる（KOS の Makefile.rules 経由）、`%u` と `long` の不一致 → 同じ Sonnet に依頼（gdprobe と同じく、引用符なしで渡して C 側で文字列化する方式に）。
- 教訓：Windows だけでテストしていると Linux や KOS の環境差を見逃す → CI で両方を回す意味があった。

### R51 さらに追加の並列割り当て（Opus、ユーザーの指示）
| モデル | 作業 | 担当ファイル |
|---|---|---|
| Sonnet | G1：ボード対応の FPGA ローダー（`PsProfile`、再試行、タイムアウト、`board-v55`／`board-v60`）。v5.5 の動作は変えない。偽 FPGA でのホストテストは新クレート `common/psload` | `cyclone.rs`・`main.rs`（FPGA 部分）・`build.rs`・`Cargo.toml` の feature・`common/psload/`・CI |
| Sonnet | 「NetGD ならこう答える」予測記録ツール（mksdcard のイメージに対する NetGD の応答をプローブ形式で出力。純正の記録とすぐ比較できる） | `common/discimg/examples/expect.rs`、`tools/netgd-expect/` |
| Fable | 自己更新の対策 B（ロックで守る常駐ブート領域）の設計（2E/4E の配置、ビットストリームの3つの想定、SD から読む案） | `docs/design/fw-bootloader.md` |
| Haiku | 計画書の「いまの状態」を最新化 | `docs/PLAN.md` の該当節 |
- 実行中の作業：`netgd-recv` の修正、R45 の修正、`netgd-fwupd`（いずれも Sonnet）。

### R52 BBA 経由のファーム更新アプリ `tools/netgd-fwupd`（Sonnet 実装、Opus がテストを確認）
- KOS アプリ（`main.c`・`g1dev.c`）＋ホストでテストできる中核（`fwcore.c`：OGFW の検査と `0xF9` の状態遷移、結果の文章）、結果ファイルは 4 KB ずつ＋flush。
- **手順**（`fwupdate.rs`・`fwupdater/main.rs`・`ide.rs` の `handle_fw_command` に準拠）：セカンダリの IDENTIFY の型番に「OpenGDEMU」か「NetGD」が含まれるときだけ進む（**純正 GDEMU にはセカンダリが無いので何も送らない**）→
  画面で確認し A+X+START+上 を3秒長押し → arm（feat 0x4F）→ enter（0x53）→ イメージごとに header（0x55）・data（0x56、64 ブロックずつ）・verify（0x57）→ 全部が検証済みのときだけ reset（0x58）。
  **強制リセット 0x59 は定数すら無く、送らないことをテストで確認**。再試行は Overrun・FlashError・CRC 不一致などだけ（最大2回、ヘッダから）。BadTarget・BadVector・Locked・タイムアウトは再試行しない。
- 追加：前回の失敗で RAM 上の更新プログラムが残っている場合を検出して続きから送る（arm が拒否されたら verify を送って応答で判別）。完全で未確定のイメージがあれば、その確認で確定する（副作用）。
- **確認（Opus）**：テスト 872 項目パス（共有のテストベクタ、偽の更新プログラムでの成功・各エラー・タイムアウト・再開、2E/4E の実イメージ）。KOS 部分は構文チェックのみ（KOS CI で初コンパイル）。
- **未確認**：実機との PIO の手順、enter 直後の状態の取り方、IDENTIFY の型番の判定（改名で型番を変えたら要更新）。転送中の電源断の窓は R46 のとおり残る。

### R53 R45 の修正（Sonnet、Opus がテスト・ビルドを確認）
- open/detect の窓は既定で無効（`APPLY_SWAP_WINDOW = false`、再び有効にする条件をコメントに列挙）、ハードリセットで窓を消す／GDEMU.INI をバイト列で行ごとに解析（CR/LF/CRLF、BOM、512 バイト超はバッファを使い回して全部読む、非 ASCII の行だけ無視）／
  `reset_goto` と END の再マウントの前に INI を読み直す／`MOUNT_NAME` を使うたびに消す／CDI で FAD 150 より前に始まるトラックは足りない分を飛ばす（全部が下なら BadCdi）／
  CMD25 より前に拒否した書き込みも STATUS に失敗として記録／GPT の保護 MBR なら BEGIN を拒否。
- **確認（Opus）**：discimg 89・gamecfg 28・lzma 5 件パス、4E・2E とも警告は従来の 13 件、2E の text 118,312。コミット `16c4fdf5`。

### R54 自己更新の対策 B の設計（Fable）
- **詳細**：`docs/design/fw-bootloader.md`。
- **結論**：R37 の案（ビットストリームをロック領域に置き、復旧は `0xF9` だけ）は**勧めない**。電源を入れ直すと Dreamcast は `netgd-fwupd` を読み込めない（dcload のディスクを NetGD 自身が提供しているため）。`0xF9` だけの更新モードは送信側が RAM にいる間しか役に立たず、それは対策 A で足りている。
- **推奨「B-SD」**：0x80000 の 8 KB（ロック領域0）に常駐部（クロック、アプリの記述子・CRC・ベクタの検査、VTOR でジャンプ）＋ **SD からの復旧**（カードのルートの `NETGD.OGF` をポーリングの HSMCI と読み取り専用の FAT32 で読む。FPGA・Dreamcast・LAN は不要）。
  起動条件：アプリが無効、電源投入時にボタン、アプリからの GPBR 要求。消去の前にファイルを完全に検査し、アプリの先頭2ページを最初に消して最後に書く → 電源断でも再び復旧に入るだけ。
- **試作で計測したサイズ**（スクラッチパッドの試作、未実行）：常駐の基本 1,072 B、＋SD 復旧 4,308 B（8 KB に収まり 約 3.5 KB 余る）、＋FPGA ローダー/LZMA なら 7,868 B（8 KB ではきつく 16 KB が必要）。
- **2E の配置**（アプリは 0x82000 から 122,880 B）：Cyclone II（49.6 KB）埋め込みで残り 約 4.1 KB、AG16K 小（40 KB 以下）埋め込みで 約 13.9 KB 以上、AG16K 大（55〜75 KB）は SD の `NETGD.BIT` をアプリが読む形で 約 53 KB。
  埋め込める上限は 8 KB の予備を残すと約 46 KB。4E は常駐 8 KB＋アプリをプレーン0、ビットストリームはプレーン1。
- アプリは自己完結のまま（ローダー・LZMA・ビットストリーム・RAM 更新プログラムは今のまま）、`"NGAP"` 記述子と CRC トレーラを付けてオフセットでリンク。OGFW 形式 3。FPGA の起動が CRC 検査のぶん 約 20〜55 ms 遅れる（見積もり）。
- ロック：常駐部が起動時に自分の領域をロック（CLB はどこにも書かない）。EEFC コマンドは EWP・GLB・（常駐部だけ）SLB の許可リストに限定。今のページ0の EWP の語 `0x5A000003` はセキュリティビットの語 `0x5A00000B` と1ビット違いだが、B では EWP の引数が常に 32 以上なのでその語は作られない。
- B の後も SWD が必要なもの：常駐部の書き換え・不具合、最初の書き込み、ボタンが使えない基板で CRC は正しいが動かないアプリ。A で残っていた窓（転送の中断、ページ0の書き込み、強制リセット、ビットストリームの更新失敗）は SD で復旧できるようになる。
- **オーナーの判断事項**：復旧経路（SD だけを推奨）、8 KB か 16 KB か、今の形式2の更新プログラムで SWD なしに移行するイメージを許すか、自己ロックか SWD 時のロックか、更新のきっかけ、ファイル名と LED の表示（ロック後は変えられない）。
- **実機での確認が必要**：VTOR を移した embassy の割り込み、オーナーのカードでのポーリングの SD 初期化、ロックが EWP を止めつつ SWD で確実に書き直せること、FPGA の遅れを Dreamcast が許すか。

### R55 予測記録ツール `tools/netgd-expect`（Sonnet、Opus が compare のテストを確認）
- `common/discimg/examples/expect.rs`：GDI/CDI をファームと同じ方法で読み、`atapi` の応答ビルダと `ide.rs`（HEAD）の包み方（ステータス、UA、REQ_ERROR は常にゼロ、REQ_MODE、`52 00`、CD_READ はバイト1を無視して 2048 バイト）で、
  プローブと同じ形式の記録を出す。時間に関わる値は `-`。`tools/netgd-expect/expect_sd.py` は mksdcard の出力全体を、プローブの切替実行と同じ形の1つの記録にする（`07` は ILLEGAL REQUEST でディスクはそのまま）。
- 検証（Sonnet）：予測記録どうしの比較で差 0、`--manifest` で 4,172 一致・0 不一致、テスト 10 件。`compare.py` に `--only-common`（片方にしか無い項目を無視）を追加（既定の動作は不変、Opus がテストを再実行して確認）。
- 使い方：純正の記録が届いたら `compare.py --only-common <純正> <予測>` → 差分がそのまま D-1〜D-5 などの判断材料になる（README に対応表）。
- 前提：UA の出方、切替後2回目の TUR で READY、ABRT 時の irr など、HEAD の `ide.rs` の読解に基づく。`ide.rs` が変わったら例の中の定数（版 5.20.0、REQ_MODE）を更新する。

### R56 対策 B の方針決定と S0〜S2 の割り当て
- ユーザーが Opus の推奨（下の判断の表 D1〜D7）を受け入れ、実機の要らない段階 S0〜S2 の並列実施を指示。
- 割り当て：Sonnet = **S0** `mcu/bootcore`（純粋ロジック、FAT32 リーダー、形式3の解析、SD 復旧の状態遷移、ロックビットと「書き込み中は読めない」を持つフラッシュの模型で電源断を総当たり）／
  Sonnet = **S1** OGFW 形式3（`fwimage`・`fwupdater` の `logic.rs`・`netgd-fwupd` の `fwcore.c` に共通ベクタで。今の基板は形式2のまま、形式3は feature `resident` のときだけ）。
- **S2（アプリを 0x82000 にリンク、VTOR、クロック初期化の冪等化、CI で両配置）は、FPGA ローダーの作業（`main.rs`・`Cargo.toml`・`build.rs`・CI を編集中）が終わってから**割り当てる（ファイルが重なるため）。

### R57 基板ごとの FPGA ローダー `common/psload`（Sonnet 実装、Opus がテストと3種のビルドで確認）
- 問い：AG16K（6.0）でも v5.5 の Cyclone II でも同じコードで FPGA を設定できるか。電源が入らない FPGA で固まらないか。
- 結論：受動シリアルの手順を純粋ロジックのクレート `common/psload` に切り出し、ピンと時間はトレイト（`PsPins`・`PsClock`）で渡す。基板ごとの差は `PsProfile`（タイミング・ビット順）。
  タイムアウトでエラーを返し、再試行の方針もクレート側。`cyclone.rs` はこれを呼ぶだけになった。
- feature：`board-v55`（既定）／`board-v60`（= `sam3u2e`、ビットストリームは任意の `fpga/agm/output/OpenGDEMU_ag16k.rbf`、無ければビルドは通り起動時に `NoBitstream`、LED 5回点滅）／`ps-msb-first`（AG16K のビット順は推測のため切替用）。
- 根拠：`common/psload/src/lib.rs`、`tests/equivalence.rs`（旧ループを文字どおり移植して波形を比較）、`tests/sim.rs`。
  Opus の実行結果：`psload: 17 passed, 0 failed`、4E・2E・v60 のビルドすべて exit=0（警告 12 件は既存のもの）。
- 信頼度：ホストで確認済み。**6.0 のローダーのピン5本は v5.5 のものを仮に使っており未確認**（`cyclone::pinmap`）。実機では未検証。
- CI：`host-tests` に `common/psload` を追加。
- 関連：`mcu/opengdemu/src/cyclone.rs`・`main.rs`・`build.rs`・`Cargo.toml`、`docs/research/ag16k-config.md` §6。

### R58 S0：常駐部の純粋ロジック `mcu/bootcore`（Sonnet 実装、Opus は報告を確認、Fable のレビュー待ち）
- 問い：対策 B の常駐部（SD 復旧）のロジックを、実機なしで電源断まで含めて検証できるか。8 KB に収まるか。
- 結論：依存なしの `no_std` クレート。モジュールは `crc`（4ビット表 64 B、残差 `0x2144DF1C`）・`part`・`app`（`APP_BASE`、最大 0x1E000、記述子・トレーラ・ベクタ検査）・
  `fcr`（EEFC コマンドは EWP・GLB・SLB だけ。プレーン0の EWP はページ 32〜511、SLB は許可フラグ付きでページ 0〜31）・`flash`（トレイト）・`fat`（FAT32 リーダー、512 B バッファ1つ、Brent の循環検出）・
  `ogfw`（形式3専用、ヘッダ CRC はバイト 0..31 と 36..39）・`update`（`sd_recover`）・`boot`（`decide`、GPBR の合図 `"NGRC"`）。
- S1 との整合：`FORMAT.md` の形式3と共通ベクタ（`header3`・`desc`・`trailer`・`image3`・`vtable`・`crc32`）をすべて bootcore でも検査し一致。形式2の行はすべて `BadHeader`。
- テスト 54 件すべて通過（`basics` 19・`fat` 17・`update` 11・`power_cut` 7）。
  - `fcr_word` を全コマンド×引数で総当たり：プレーン0（SLB なし）で作れる語は 481 個（EWP 480＋GLB 1）だけで、SGPB・CGPB・CLB・EA・WP の語やセキュリティビットの語 `0x5A00000B` は作れない。
  - 電源断の総当たり：すべての EWP で「未開始・消去済み・k バイトまで書込み・消去途中・ゴミ」を試し、起動判定が受け入れるのは旧イメージか新イメージそのものだけ。2E 空フラッシュで 17,442 通り、新旧入れ替えで約 46,000 通りなど。再開時の二度目の断も 1,000 通り超。
  - SD の読み取り失敗・1バイト破損をすべての読み取り位置に入れても「正しく見えて中身が違うアプリ」は残らない。
- サイズ（thumbv7m、opt s、LTO、`sizeprobe`）：全体 約 5.4 KB（memcpy 等 1.2 KB を含む）、ロジック 約 4.0 KB。HSMCI の SD 読み取りと起動コードはこれに加わるが、8 KB に余裕あり（見積もり）。
- 実装上の判断：(1) 最初のチャンクを最後に書くため SD を3回目に読む、(2) `fcr_word` はプレーンを取る（EEFC1 はページ0の EWP が必要。EEFC1 に GPNVM は無いので害なし）、
  (3) ビットストリームだけのファイルは `NoApp` で拒否、(4) FAT は MBR の種別 0x0B/0x0C のみ、0xEE（GPT）は拒否、BPB の矛盾も拒否。
- 未確定：GPBR の合図 `"NGRC"` は Sonnet の提案、EWP とポーリングは実機では RAM から実行する必要がある（`sizeprobe` の実装は寸法用で未実行）、LED の表示は保留（D6）。
  テスト用の FAT32 イメージは自作の生成器によるもので、独立したフォーマッタとの照合はしていない。
- 信頼度：ホストテストで確認済み（Opus は報告とファイル構成を確認、テストの再実行は CI に任せる）。実機では未検証。
- CI：`host-tests` に `mcu/bootcore` を追加。
- 関連：`mcu/bootcore/`、`docs/design/fw-bootloader.md`、`tools/fwimage/FORMAT.md`。

### R59 S0 `bootcore` のレビュー（Fable、`cargo test` 54 件通過を再確認）
- 問い：常駐部のロジックに、常駐領域を書き換える経路や、壊れた SD のファイルで間違ったアプリを受け入れる経路がないか。
- 結論：ホストで再現できるそのような経路は**見つからず**。ただし、許可リストがまだ許しているもの、`Flash` トレイトと模型では表せないもの、復旧の繰り返しについて指摘がある。
- 指摘（重い順）：
  1. **必須（S3 の前）**：`Flash` トレイトが `ewp_start` と `ewp_poll` に分かれていて（`src/flash.rs:39-56`）、ポーリングのループが flash 上の bootcore のコードになる。2E ではプレーン0を書きながらプレーン0から命令を読むことになる。
     模型が数えるのは `Flash::read` のデータ読み取りだけなので、`violations == 0` は命令フェッチについて何も示さない。→ RAM 上の1つの関数で行う、ブロックする `ewp` だけにする（タイムアウト付き）。
  2. SLB の引数 0..31 を許している（`src/fcr.rs:117`）。データシートでは「ページ番号」とも「ロックビット番号」とも読める。後者ならアプリ領域がロックされ、CLB はどこにも無いので SWD を使うしかない。SLB 1 は CGPB(1) と1ビット違い。→ 引数 0 だけにする。
  3. GLB の語 `0x5A00000A` がセキュリティビットの語 `0x5A00000B` と1ビット違い（毎回の起動で発行する設計）。→ GLB には引数 3 以上の定数を入れ（例 `0x5A00200A`）、化けて SGPB になっても効かないようにする。距離のテストを GLB・SLB にも広げる。
  4. 復旧の要求を消すものがない（`src/boot.rs:22-28`）。GPBR0 はリセット後も残るので、復旧が成功してもリセットのたびに書き直し続ける（約 1 万回の書き換え寿命を消費し、アプリが起動しない）。ボタンが押しっぱなしでも同じ。
     → API で消す義務を表す。同じイメージなら書き込みを省く。真理値表のテストは同じ式を計算し直しているだけ。
  5. プレーンとレジスタの組み合わせを実装側に任せている（`src/fcr.rs:79-93`）。P1 の EWP 0..31 の語を EEFC0 に書けば常駐部自身のページになる。→ アドレスと語を組にした型にし、`Part` を受け取り、SLB は明示的に許可したときだけ。
  6. `erase_head` が消去後に 0xFF をそのまま要求している（`src/update.rs:171-175`）。弱いセル1つで復旧が毎回失敗する。→ 消去後に「記述子として読めない」ことを確かめれば足りる。
  7. FAT は自作の生成器のイメージでしかテストしていない（FAT の予約上位4ビット、32 GB 級の配置、FAT ミラーのフラグ、LBA0 が BPB に見える MBR、パーティションは最初の項目だけ）。拒否側に倒れるので誤書き込みにはならないが、ロック後は SWD でしか直せない。→ **ロックの前に** mksdcard・mkfs.fat・Windows のフォーマットのイメージで試す。
  8. 注記：2回目の読み取りパスではヘッダが同じかしか確かめない。ボタンで要求した復旧は、検証後にカードが壊れると有効な旧アプリを失う（設計どおりだが明記する）。
  9. 小さな点：FRDY が上がらないと `Flash::ewp` は永久に回る、`lock_mask_at` は `pub` で dest < 0x80000 だと下にあふれる、Brent の `steps += 1`（デバッグビルドだけ）。
- 実機で確かめる必要がある項目：
  - 正誤表 46.1.1.3 / 46.2.1.2：書き込み中は FWS = 6 が必要（設計にもコードにも書かれていない）。
  - FLOCKE・FCMDE は FSR を読むと消えるので、FRDY を見た同じ読み取りから取る。ラッチへの書き込みは 32 ビット単位だけ。
  - 4E の GPNVM2（0x80000 に割り当てるプレーンを入れ替える。許可リストに GGPB が無いので常駐部は確かめられない）。
  - 不安定なセル、未知の CHIPID の扱い、6.0 のボタンのピン（浮いていると毎回復旧）、上の 2・3（SLB の引数の意味、GLB に引数を入れても同じ動作か）。
- 確認済みの主張：テスト 54 件、`fcr_word` が作れる語の範囲（数まで一致）、ヘッダ CRC の範囲、検査の順序と判定、`lock_mask_at` が `logic.rs` と同一、書き込みの順序、電源断の総当たりの判定、FAT・OGFW の算術にあふれが無いこと。
  模型の中でだけ確認：書き込み中の読み取り、ロックと FLOCKE、電源断の結果の種類、4E はアプリが先の順序だけ。未確認：実際の EEFC の動作、サイズ、独立にフォーマットしたカードとの互換。
- 対応：1〜6・8・9 を Sonnet に修正させる（R60 で記録）。7 は S3 のロック前の条件として設計書 §6-3 に加える。正誤表と実機の確認項目も設計書に追記。
- 資料：データシートのテキストはスクラッチパッドの `sam3u.txt`（リポジトリには無い）。
- 信頼度：コードを読んだ結果とホストテスト（確認済み）／実機の挙動は一次資料の読解（未確認）。
- 関連：`mcu/bootcore/`、`docs/design/fw-bootloader.md`。

### R60 S2：アプリを 0x82000 にリンクする feature `resident`（Sonnet 実装、Opus が差分を確認）
- 問い：常駐部の後ろ（0x82000）にアプリを置き、S1 の封印の約束（`.app_desc`・`.image_crc`）を満たし、既定のビルドを変えずにできるか。
- 結論：できた。feature `resident` のときだけ `link/<part>_resident.x` を使う（既定の `link/*.x` は変更なし。設計書 2-5 は「その場で編集」と書いていたが、既定を変えないため別ファイルにした）。
  - リンカスクリプト：FLASH は 0x82000〜（長さ 0x1E000）、`.app_desc` を 0x82100、`.image_pad`（0xFF で埋める）＋4 バイトの `.image_crc` で 512 バイト境界に終わる。ASSERT 4 つ（ベクタ表 ≤ 0x100、記述子 32 B、トレーラ 4 B、終わりが 512 の倍数）。
  - `src/resident.rs`：`#[pre_init]` で VTOR = 0x82000（`.data`/`.bss` の初期化前。常駐部も書くが、プローブから直接起動しても動くよう二重に書く）、`global_asm!` で記述子（"NGAP"、版 1、長さと CRC は 0 で `fwimage` が埋める、ビットストリームの番地・長さ、種別と版）。
  - クロック（`embassy-atsam3/src/clocks.rs`、`resident` のときだけ）：すでに同じ設定なら何もしない。PLLA か UPLL で動いていれば、PLLA を書き換える前に MCK を主発振に切り替える。`efc::init`（FWS=4）は繰り返しても無害なのでそのまま。
  - CI：ファームのジョブに `resident`（4E）と `board-v60,resident`（2E、`DEFMT_LOG=off`）のビルドを追加（成果物は既定の ELF のまま）。
- 根拠（Sonnet の測定、`llvm-nm`/`llvm-objdump`）：既定の 4E・2E・v60 はフラッシュの内容が変更前とバイト単位で同一。4E resident：ベクタ表 0x82000、`.app_desc` 0x82100、Reset 0x82121、`.image_crc` 0x92ffc（イメージ 69,632 B）、ビットストリームは 0x100000。
  2E resident：ビットストリームはイメージ内（`.flash1` 0x92ee0）、イメージ 119,296 B（上限 122,880 B まで残り **3,584 B しかない**）。v60 resident（.rbf なし）：65,536 B、記述子のビットストリーム番地 0・種別 0。
  `fwimage seal` が3つとも成功、4E は `fwimage build --format 3` → `inspect` が更新プログラムの検査を全部通過。`mcu/bootcore/examples/check_sealed_elf.rs` が3つとも OK（1ビット反転で失敗することも確認）。
- Opus の追加：`resident` のビルドでは今のアプリ内更新（形式2、0x80000 から書く）が常駐部を消してしまうため、`fwupdate::handle` が武装を常に拒否するようにした（S5 まで）。
- 指摘された設計上の点：(1) 4E では記述子の CRC とトレーラはプレーン0（コード）だけを覆い、プレーン1のビットストリームは覆わない（LZMA の展開と FPGA 自身の CRC だけが頼り）、
  (2) `WDT_MR` は一度しか書けないので、常駐部が書いたらアプリの `wdt::disable()` は無視される。常駐部とアプリで合わせる必要がある、(3) 2E は空きが 3.5 KB しかない。
- 信頼度：ビルドと ELF・`fwimage`・bootcore の検査で確認済み。**実機では未検証**（VTOR を移した状態での embassy の割り込み、クロックの早道、常駐部からのジャンプ）。CI はまだ GitHub で走らせていない。
- 関連：`mcu/opengdemu/link/*_resident.x`・`src/resident.rs`・`src/fwupdate.rs`・`build.rs`・`Cargo.toml`、`mcu/embassy-atsam3/src/clocks.rs`、`.github/workflows/build.yaml`。

### R61 R59 の指摘の修正（Sonnet、Opus が報告と差分の範囲を確認）
- 結論：R59 の 1〜6・8・9 をすべて修正。`cargo test` 60 件通過（basics 19・fat 17・power_cut 7・update 17）。
  1. `Flash::ewp(cmd: FcrCmd, data) -> Result` の1つだけに（RAM の1関数で行う前提をコメントに明記）。模型は `ewp` の中での `read` と再入を違反として数え、電源断も `ewp` の中で起こす。
     `Timeout` を追加し、すべての EWP でタイムアウトを入れても「間違ったアプリ」は残らず、再実行で完了することをテスト。
  2・3. SLB は引数 0 だけ、GLB は引数 `0x20`（語 `0x5A00200A`、SGPB 0 との距離 2）。作れる 995 語すべてと危険な語（GPNVM 0..2 の SGPB/CGPB、EA・WP・CLB の 0..512）の距離をテスト。
     プレーン0のページ 32 以上の EWP は SGPB・CGPB・EA・CLB と距離 2 以上（距離 1 は同じページの WP だけで、書き戻しの確認で分かる）。
  4. `Action::Recover { clear_request }`、呼び出し側の手順（GPBR0 を先に消す、成功したらリセットせずアプリへ飛ぶ）をコメントで規定。
     `already_installed`：フラッシュのアプリが有効で、長さとトレーラ CRC（4E はビットストリームの CRC も）がファイルと同じなら書かない。ボタンを押したままリセット5回で EWP 0 回をテスト。真理値表は 18 行の明示的な期待値に。
  5. `FcrCmd`（非公開のフィールドにレジスタ番地と語）、`Part` を受け取り 2E のプレーン1は作れない、SLB は明示的な引数。EEFC0 = 0x400E0800、EEFC1 = 0x400E0A00（データシート）。
  6. 消去後は「記述子として読めない」ことを確認（弱いセルでも復旧できる。消去が効かなければ EWP 2 回で `Verify`）。
  8. 2回目・3回目の読み取りでイメージの数と順序を確認（読むたびに順序が入れ替わるカードで `Changed`）。
  9. `lock_mask_at` は範囲外で「全部ロック済み」を返す、Brent の数え上げは `wrapping_add`。
- サイズ：`sizeprobe` で 5,902 B（R58 の 約 5.4 KB から約 0.5 KB 増）。8 KB に入るが、HSMCI と起動コードを足すと余裕は小さい。
- **残った危険（判断した）**：SLB 0 の語は CLB 0 の語と1ビット違い。SLB の引数は 0 しか安全でないので消せない。CLB 0 になっても常駐部のロックが外れるだけで、壊れはしない。
  → 常駐部はロックの後で GLB を読み直し、外れていれば次の起動でまたロックする（D4 の「起動のたびに自己ロック」で吸収）。判断の表に記録。
- そのほかの注記：GLB に引数 0x20 を入れて同じ動作かは実機で確認（R59 の一覧のとおり）。同じイメージかどうかは長さと 32 ビット CRC で見る（衝突しても、有効で同じ長さのイメージを書き直さないだけ）。
  ボタンを押したままだと起動のたびに SD の読み取りとフラッシュの CRC 計算が1回走る（書き込みは無い）。ボタンで要求した復旧は、検証後にカードが壊れると旧アプリを失う（設計どおり、設計書に明記）。
- 信頼度：ホストテストで確認済み（Sonnet の実行。CI でも再実行される）。実機では未検証。
- 関連：`mcu/bootcore/src/{flash,fcr,boot,update,fat}.rs`・`tests/`・`sizeprobe/`。

### R62 `netgd-recv` の修正の引き継ぎ（Sonnet → Fable）と「テストが固まる」件の原因
- 問い：`sweep_medium_strided` で `test_host.exe` が固まったのは中核の無限ループか。R48 の 11 項目と CI の失敗は直ったか。
- 結論：**固まったのではなく遅かっただけ**。`run_tests.py` の作業フォルダが `test/_work_*`（E: = USB 接続の HDD、WD My Book Duo）にあり、模擬カードは書き込みコマンドのたびに flush、切断点ごとにイメージをコピーして子プロセスを 2〜3 個起動していた。
  同じテストが C:（NVMe）なら 10.3 秒、E: なら 464.5 秒（切断点あたり約 5.5 秒）。止めた時点でもファイルは更新され続けていた。
  - 中核の確認：Windows で子プロセスの上限 25 秒で通過。Linux（WSL、gcc 13）で中サイズのイメージの全切断位置（高速・低速の経路、読み戻しなし）3,270 通りを子プロセスの上限 10 秒で実行、タイムアウト 0、不変条件すべて成立。`src/*.c` のループを全部読み、上限のないものは無い。
  - 実機で上限なく待つのは KOS の g1ata の中（60 秒のウォッチドッグで対処。生の ATAPI 経路も対象に追加済み）と dcload の `/pc/` 呼び出しだけ。
  - ついでに見つかったテスト側の不具合：`sim_open` がイメージを開けないと `w+b` で空のファイルを作り、カードを黙って置き換えていた → 失敗するように修正（作るのは `mkimage` だけ）。
- テストの仕組み：子プロセスごとに上限（`NETGD_CHILD_TIMEOUT`、既定 120 秒、超えたら FAIL）、テストごとに上限（`NETGD_TEST_WORK`/`NETGD_TEST_TIMEOUT`、既定 1800 秒）、作業フォルダはシステムの一時フォルダ。
  既定は quick（351 切断点）、`--full-sweep` / `NETGD_SWEEP=full` / `CI=true` で full（567）。quick は full の 13 刻みで飛ばしていた中サイズのコミットの窓も含む。
- 結果：Windows（MSYS2 gcc 16.1）quick 29/29 OK 34.6 秒、full 29/29 OK 55.5 秒。Linux（WSL Ubuntu 24.04、gcc 13.3、CI と同じコマンド）full 29/29 OK 11.3 秒。`Makefile.host` は警告 0（`-Wextra` でも）。
- CI の修正：KOS は `-DNG_JOBDIR_DEFAULT=\"...\"` が `kos-cc` を通らなかったのが唯一のエラー → `Makefile:17` で引用符なしの `-DNG_JOBDIR_RAW=/pc/netgd/dc1` を渡し、`xport_pc.h` で文字列化（gdprobe と同じ方法。Sonnet はヘッダだけ直していた）。
  `%u` は警告だけで Sonnet が修正済み。Linux の `direct.h`・`size_t` も Sonnet が修正済み。netgd-send は 5f4e02d8 以降緑。`build.yaml` の「約 6.5 分」の注記を「約 15 秒」に修正（Opus）。
- R48 の 11 項目：すべて Sonnet が修正済みで、Fable が1つずつ確認し両方のホストで通過（UA で VERSION を1回再送、BEGIN 後のエラーで END、フォルダ引数の検査、FAT の読み取りを二重読み、FSInfo を使わない、SESSION+CHECKSUM の無いファームは書く前に拒否、
  `atapi()` の後の SLAVE 選択、64 ビットのウォッチドッグ値を割り込み禁止で読み書き、読み戻し中の取り消しと進捗、直接書き込みの前提条件の確認、一覧の切り詰めほか）。
- **残った懸念（未対処）**：4 と 5 の組み合わせで、マウントのたびに FAT 全体を1セクタずつ2回読む。128 GB・32 KiB クラスタで約 65,000 回の PIO コマンドと見積もられ、`NGD:HELLO` まで何も出力しない。数十秒〜数分かかり、PC 側のタイムアウトに当たるおそれ。
  → FAT をまとめて読んで FatFs の空き数を設定する方式が対策候補（後続の作業）。
- 未検証：KOS の実コンパイラでは未ビルド（`fwxfer_kos.c` と変更した `dev_kos.c` は次の `kos.yaml` が初めて）。スタブのヘッダで `-fsyntax-only` は警告 0。GitHub 上の Linux CI もこれから。実機では何も動かしていない。DMA の代替経路と UA の再送は模擬だけ。
- 信頼度：ホストテストで確認済み（Fable の実行）。
- 関連：`tools/netgd-recv/`（25 ファイル＋`src/fwxfer.h`・`src/fwxfer_kos.c`）、`.github/workflows/build.yaml`。

### R63 残りの課題の並列割り当て（Opus）
- ユーザーの指示「全部並列で進めて」により、実機の要らない課題を次のように割り当てた（2026-11-20）。
  - Fable：`netgd-recv` のマウント時間の改善（FAT をまとめて読み、空き数を自分で数えて FatFs に渡す。進捗の出力）。
  - Sonnet：AG16K のビットストリームを作る道筋の調査と、可能な範囲の合成（`docs/research/ag16k-toolchain.md`）。
  - Fable：2E でのビットストリームの置き場所の設計（埋め込み／SD の `NETGD.BIT`／併用／圧縮の改善、`docs/design/g1-bitstream-storage.md`）。
  - Sonnet：G3-4 の SD 読み込みの高速化（読み込み経路の調査 `docs/research/g3-read-path.md`、複数ブロック読み出し等を feature の裏で実装）。
  - Sonnet：常駐部の FAT リーダーを本物のフォーマッタ（mkfs.fat、mtools、mksdcard の出力）のイメージで試験（`src/` は変えず、問題は報告）。
  - Sonnet：GDI の引用符付きファイル名などの書式の違いへの対応。
  - Haiku：`docs/PLAN.md` を現状に合わせて更新。
- 後回し：P3 の警告掃除とクレート名の変更（`mcu/` の作業と重なるため最後）。

### R64 `docs/PLAN.md` の更新（Haiku）と、未修正だった CDI の問題
- PLAN.md を LOG R1〜R62・判断の表・git の履歴に合わせて書き直した（状況表、実装済みの一覧、ツール、フェーズ、自己更新の節。すべて実機未検証と明記）。
- **訂正**：Opus の指示では「トラックが2本の CDI でセッション2が返らない問題は R45 で修正済み」としたが、**誤り**。LOG にあるのはプリギャップの修正（R36）だけで、
  3番目以降のトラックが無いと LBA 45000 を仮定するコードは残っている（`mcu/opengdemu/src/gdi.rs:835` は CDI、`:1073` は GDI）。Haiku が LOG とコードを照合して見つけた。PLAN では未修正として載せた。
  → GDI の書式対応の作業（同じ `gdi.rs` を触る可能性がある）が終わってから修正を割り当てる。
- 信頼度：コードで確認済み（Opus が該当行を確認）。

### R65 GDI の書式の違いへの対応（Sonnet、Opus は差分の範囲を確認）
- 結論：`common/discimg/src/gdi.rs` で、`"` で始まるファイル名は閉じる `"` まで1つの名前（空白・タブを保持）、閉じない引用符は行末まで、空の `""` は空の名前、先頭の UTF-8 BOM を読み飛ばす。
  引用符なしの名前、32 バイトの上限、エラー、プリギャップの扱いは不変。CRLF/LF・タブ・行末の空白・余分な欄・大文字小文字はもともと許容しており、テストで固定。`discimg` のテストはすべて通過。
- 根拠：Flycast の `core/imgread/gdi.cpp`（引用符の中は空白を保持、エスケープなし、閉じない引用符はエラー）https://raw.githubusercontent.com/flyinghead/flycast/master/core/imgread/gdi.cpp 、
  実在の GDI の例 https://forums.libretro.com/t/dreamcast-gdi-file/17787 、列の構成 https://multimedia.cx/eggs/?p=4745 （二次資料）。
- **ファームは 8.3 の名前しか開けない**（`mcu/opengdemu/src/gdi.rs` の `Gdi::push` が `ShortFileName::create_from_str` を使い、空白や 8.3 に収まらない名前は `BadFilename`。カード上の `Track 01.bin` は `TRACK0~1.BIN` のような別名になり、GDI の文字列から導けない）。
  → 今回の修正はホストのツールにだけ効く。ファームで長い名前を扱うには、ディレクトリ走査で LFN を照合する必要がある（小さな変更ではない、後続の課題）。`netgd-send` は改名して `disc.gdi` を書き直すので、BBA 経由で書いたカードは問題ない。
- `tools/netgd-send/netgd_send/image.py`：引用符付きの名前は正規表現で対応済みだったが、BOM で `int()` が失敗していた → BOM を除去（3 行）、`TestParseGdi` を追加（7 件通過）。mksdcard は GDI を書くだけで読まない。
- 未確認：netgd-send と mksdcard の全テストはこの PC では待ちきれず、CI に任せる。
- 関連：`common/discimg/src/gdi.rs`・`tests/gdi.rs`、`tools/netgd-send/netgd_send/image.py`・`tests/test_netgd_send.py`。

### R66 6.0 のビットストリームの置き場所の設計（Fable、`docs/design/g1-bitstream-storage.md`）
- 問い：SAM3U2E（128 KB、SPI フラッシュなし）の 6.0 で、AG16K のビットストリームをどこに置くか。
- 結論（推奨）：**SD の `NETGD.BIT` から読むのを 6.0 の既定にする**。実物のビットストリームが約 45 KB 以下と分かった場合だけ、埋め込みをビルド時の選択肢として残す。
- 測定（スクラッチパッドの ELF、`DEFMT_LOG=off`）：ビットストリームの無い v60 のビルド（65,132 B）はローダーと LZMA が消えている。実際に FPGA を設定する 6.0 のアプリは約 69.1 KB。
  埋め込みの上限は、常駐部なしで 62,008 B（コードの伸びしろ 8 KB を残すと 53,816 B）、常駐部ありで 53,532 B（同 45,340 B）。見積もり 55〜75 KB は常駐部ありでは入らない。
- 圧縮の改善では埋まらない：LZMA の辞書 8 KiB で約 2 %、空の `blinky16k.bin` でも 45 % が非ゼロで RLE は逆効果。乱数のビットによる粗い模擬では 61〜84 KB（弱い根拠）。変わりうるのは AGM 独自の LZW だけ（Supra で作るまで不明）。
- 設計：SD は FPGA に依存しない（HSMCI と DMAC は MCU だけ）。ファイルは 512 バイトの OGFW 形式3ヘッダ（新しい `kind = 2`）＋生の `.rbf`。既存の更新プログラムと bootcore は未知の kind を `BadHeader` で拒否するので、誤ってフラッシュに書かれない。
  起動時に `NETGD.BIT`→`NETGD.BAK`→`NETGD.NEW` の順に探し、ヘッダを確かめて `psload` に流す。最後のチャンクはファイル全体の CRC を確認するまで送らない。新しい静的 RAM は不要（`CD_READ_BUF` を使う）。
  起動時間は埋め込みとほぼ同じ（±0.3 秒、見積もり）。失敗時は LED 5〜8（カード無し・ファイル無し・拒否・版の不一致）、MCU のファームは無傷なので壊れない（PC でファイルを入れ直せば直る）。BBA での更新は `netgd-recv` に `sysput` を追加し、NEW→BIT の入れ替えで電源断に強くする。
- 代償：どのカードにも対応する `NETGD.BIT` が必要（純正用のカードはそのままでは動かない）。カードが無いと Dreamcast からドライブが見えない。
- オーナーの判断事項：D1〜D10（設計書）。主なもの D1 SD を既定に、D2 45〜53.5 KB だった場合、D3 生の `.rbf`＋`kind = 2`、D4 最後のチャンクを保留する CRC、D7 BIT/BAK/NEW の2世代、D8 版の不一致で停止、D9 カード無しの挙動を受け入れる。
- 実機・ツールが必要：H1 Supra で作った実サイズ（基板は不要）、H2 SD 読み取り中の DCLK の一時停止、H3 途中で切れたら CONF_DONE が上がらないこと、H4 未設定の FPGA の I/O と BIOS の反応、H5 起動時間、H6 6.0 の LED・ボタン・ローダーのピン、H7 `sysput` の電源断、
  H8 純正フラッシュの `fwbackup dump`（純正はビットストリームを埋め込んでいるはず＝AGM の圧縮で小さくできる可能性）。
- 信頼度：測定はビルド済み ELF（確認済み）、時間とサイズの見積もりは推測。`bootcore` の `NAME_BITSTREAM` は未使用なのでロック前に削除する。

### R67 常駐部の FAT リーダーを本物のフォーマッタのイメージで試験（Sonnet、R59 の 7 への対応）
- 結論：`mcu/bootcore/tests/fat_real.rs` と固定イメージ 34 個（`tests/fixtures/`、非ゼロのセクタだけを保存、合計約 184 KB、生成器 `gen_fat_real.py`）。37 件すべて通過、既知の不足を表す 1 件は `#[ignore]`。
  作り方：WSL の dosfstools 4.2 `mkfs.fat -F 32`、`sfdisk`、mtools（`mcopy`・`mdel`・`mmd`）、`mksdcard --small` の出力。CI は固定ファイルだけで動く（dosfstools 不要）。
  試した形：MBR なし（クラスタ 512 B〜32 KiB）、MBR の種別 0x0C/0x0B と開始位置 2048・63・12345・8192、パーティションが項目1、32 GB 級（SD 協会の配置ほか、目的のファイルを遠いクラスタに置く）、
  BPB 0x28 の FAT のフラグ、FAT が1つ、予約セクタ最小、FAT の項目の上位4ビットに 0xF/0xA/0x5、断片化（チェーンの飛びは 6）、長い名前・紛らわしい名前・削除済みの項目・小文字（NT のフラグ）、サブディレクトリ、NetGD のカードに近い構成、4096 バイトのセクタ（拒否）。
- **見つかった不足（実在しうるカードを拒否する、`src/` は未変更）**：
  1. 有効な FAT の指定を無視して常に FAT 0 を読む。BPB 0x28 = 0x0081（ミラーなし、有効な FAT は 1）で FAT 0 が古いと `BadChain`。Windows と mkfs.fat は両方の FAT を書くので実際にはまれ。
  2. MBR の項目0しか見ない。項目0が別のパーティションで、FAT32 が項目1にあると `NotFat32`。
- Opus の判断：常駐部はロック後に直せないので、どちらも数行で直せるなら直す（判断の表に記録）。同じ Sonnet に修正させる。
- 未実施：Windows でフォーマットしたカード（管理者権限が無く VHD を作れない）→ オーナーの手作業として残す。WSL に dosfstools・mtools・parted を `apt-get` で入れた（リポジトリ外）。
- 信頼度：ホストテストで確認済み。

### R68 `netgd-recv` のマウント時間の改善（Fable）
- 結論：マウント時に FAT 1 を 256 セクタずつまとめて読み（`ngdev` の上限）、空きクラスタを自分で数えて FatFs に渡す（`free_clst`、`fsi_flag |= 1`、FSInfo の手がかりが無ければ `last_clst` も）。`FF_FS_NOFSINFO=1` は維持（数は FAT からだけ）。
  ビット化け対策：チャンクごとに2回読んで CRC-32 を比較、最大 4 組で一致しなければ `EIO`（セッションを閉じ、何も書かない）。2回読むのは、ファームの STATUS の FNV が書き込みしか保証しないため。
- 進捗：`NGD:MOUNT pct=NN`（最大で毎秒1行）、HELLO の直前に必ず `NGD:MOUNT pct=100 fat_sectors=N ms=T`（実機ではまず `ms` を見る）。PC 側（netgd-send）は HELLO を待つタイムアウトが無く、未知の `NGD:` 行は無視するので変更不要（テストで確認）。
- 根拠：模擬ディスク 4,000,000 セクタ・512 B クラスタ（FAT 30,746 セクタ）で、読み取りコマンドが **61,500 回 → 250 回**（読むセクタ数は同じ 61,500）。
  テスト 33 件（新規 4：空き数が FAT から直接数えた値と一致、1回のビット化けは再読みで回復、持続するビット化けは `EIO` でイメージ不変、大きな FAT でコマンド数と進捗行）。
  Windows quick 35 秒・full 49 秒、WSL（gcc 13.3）警告 0・quick 17 秒・full 21 秒、netgd-send 42 件 OK。
- 実機の見積もり（未測定）：128 GB・32 KiB で 31 MiB を読む。2 MB/s なら約 16 秒、1 MB/s で約 31 秒、PIO 0.5 MB/s で約 60 秒（以前は推定 1.5〜5 分）。32 GB なら約 1/4。
- オーナーの判断（実機の `ms=` を見てから）：2回読みをやめればマウント時間は半分。代わりに1ビットの化けで空き数が1クラスタずれうる（ENOSPC の事前確認は 16 MiB の余裕があり、実際の割り当ては2回読みの `get_fat` を通る）。
- 残り：256 セクタの読み取りを KOS の g1ata とファームが PIO・DMA の両方で通すか未確認（KOS の PIO が 255+1 に分ける可能性）。**`f_expand`（連続領域の検索）はまだ1セクタずつの遅い経路**で、断片化したカードでは最大約 61,000 回になりうる（後続の課題）。
- 関連：`tools/netgd-recv/src/{ngfs,ngblk,recv_core}.c`・`ngdev.h`・`ng.h`、`test/`、`README_ja.md`。

### R69 AG16K のビットストリームを作る道筋（Sonnet、`docs/research/ag16k-toolchain.md`）
- 結論：**この PC では合成もビットストリームの生成もできない**。`amaranth_env` の Yosys（0.50、wasm）は最小構成で `read_verilog`・`synth*` が無い。Windows・WSL とも yosys・nextpnr・quartus・docker は無く、`sudo` にはパスワードが要る。
  `pip install yowasp-yosys` は権限の判定で拒否されたので中止（入っても R39 の `synth_intel` の再現までで、`synth_agm` は無い）。
- オープンな道：nextpnr は AG1KLPQ48 だけ（作業中）、AG16K の配置配線は無い。`synth_agm` は Supra 同梱の Yosys の派生版にしか無い。
- Supra の道（一次・二次資料）：(1) `yosys synth_agm -vqm` → Supra `af`（rodinia の例は AG1K/AG10K、AG16K の記録は見つからず）、(2) AGM の DDF256 の手引き：Quartus で EP4CE15F23 として合成 → `.ve` でピン → Supra の Prepare/Migrate（Quartus 13.1 と 24.1 Standard で動いた報告）。
  Supra 2026.03 の win64 zip の一覧に `bin/af.exe`・`etc/AG16KDDF256.pinmap` がある（DDF256 を知っている）。ライセンスは「Trialware」の表示、再配布は不可とみられ CI には入れられない。
  配布元：AGM 公式 https://www.agm-micro.com/solutions.aspx?id=77&p=61 、archive.org のミラー（Windows 163 MB、Linux 179 MB、未取得）。フォーラムに不正なソフトの警告があり、取得するなら隔離した環境で。
- サイズ：非圧縮 552,366 B（rodinia の `blinky16k.bin`、DDF256 で同じかは未確認）、LZMA は見積もり 55〜75 KB のまま（R66 の結論は変わらない）。
- オーナーの判断：(1) WSL の venv に `yowasp-yosys` を入れてよいか（R39 の再現と Amaranth 側の確認だけ）、(2) Supra をオーナー側で取得するか（入れば基板なしで blinky → `fpga/agm/` → `synth_agm` → `af` → サイズ測定まで進められる）。

### R70 常駐部の FAT リーダーの不足2つを修正（Sonnet）と CI の結果
- 結論：`mcu/bootcore/src/fat.rs`：(1) BPB 0x28 のビット7が立ち、下位4ビットが FAT の数より小さければその FAT を読む（それ以外は FAT 0、別の FAT への再試行はしない）。
  (2) LBA0 が BPB ならそのまま、項目0が 0xEE なら `Gpt`（従来どおり）、それ以外は MBR の4項目を順に試し、種別 0x0B/0x0C・開始が 0 でない・BPB が正しい最初の項目をマウント。どれも駄目なら最初の FAT32 候補のエラー（項目0だけのカードの結果は不変）。
- 根拠：`cargo test` basics 19・fat 17・fat_real 39（ignore 0）・power_cut 7・update 17 すべて通過。新規テスト：項目0が 0xEE なら項目1が FAT32 でも `Gpt`、有効な FAT の番号が範囲外（0x85）なら FAT 0。
- サイズ：`sizeprobe` で 5,902 B → 6,104 B（+202 B）。
- CI：61dc290d で Build and Test と KallistiOS の両方が成功（**KOS の本物のコンパイラでの初めてのビルド成功**、`fwxfer_kos.c` を含む）。

### R71 トラックが2本の CDI でセッション2が返らない問題の修正（Sonnet、R64 の訂正への対応）
- 原因：`mcu/opengdemu/src/gdi.rs:831-835`（CDI）と `:1069-1072`（GDI）が `boot_area_lba` を「番号 3 以上の最初のトラック、無ければ 45000」としていた（GD-ROM の配置の前提）。
  `discimg::atapi::req_ses_reply` はセッション1＝それより前の最初のトラック、セッション2＝以降の最初のトラック。音声 LBA 0＋データ 11700 の CDI は 45000 になり、REQ_SES(2) はトラックが見つからず中断、`prefetch_ip_bin`（`ide.rs:2372`）はイメージ外の LBA 45000 を読んでいた。データ1本の CDI も 45000。
- 根拠：Flycast `core/hw/gdrom/gdromv3.cpp`（`SPI_REQ_SES` → `libGDR_GetSessionInfo`）と `core/imgread/common.h` の `Disc::GetSessionInfo`（セッション0＝セッション数、N＝`sessions[N-1]` の最初のトラックと StartFAD、GDI はセッション1＝トラック1・セッション2＝トラック3 に固定、CDI は記述子のセッションごと）。
  `docs/research/web-findings-2026-11.md` §5 と同じ結論（起動領域は最後のセッションの最初のトラック）。（一次資料、取得は抜粋）
- 修正：`common/discimg/src/cdi.rs` に `parse_info`（`CdiInfo { sessions, boot_track }`、boot_track＝最後のセッションの最初のトラック）。`atapi.rs` に `cdi_boot_area_lba` と `gdi_boot_area_lba`（GDI は従来の規則のまま、2トラックの GDI も 45000）。
  CDI のセッション1は常に最初のトラック、セッション2はセッションが2つ以上のときだけ。`req_ses_reply` の形は不変で `ide.rs` は変更なし。ファームの `cdi.rs`・`gdi.rs`、`examples/expect.rs` を合わせた。
- テスト：新規 `common/discimg/tests/cdi_sessions.rs`（データ1本、音声＋データの2セッション＝起動 11700・REQ_SES(2) はトラック2 FAD 11850、データ＋データ、3トラックの MIL-CD＝45000、1セッション3トラック、CDI の TOC、GDI の補助関数）。
  バグを固定していた `tests/atapi.rs` と `tools/netgd-expect/test_expect.py` のテストを正しい期待値に変更。`discimg` 全通過、netgd-expect 10 件（1 skip）、ファーム 4E・2E のビルド成功。
- 限界：CDI のセッションが3つ以上だと REQ_SES(2) は最後のセッションの最初のトラックを返す（起動には正しいが中間のセッションとしては違う）。`gdi.rs` の `read_ip_header` は独自の `start_lba >= 11700` の推定のまま。
  Flycast のトラックの FAD は `start_lba + pregap`、NetGD は `data_lba + 150`。特殊なプリギャップの CDI でだけ差が出る（未変更、要確認）。
- 信頼度：ホストテストとビルドで確認済み。実機では未検証。

### R72 G3-4 SD 読み込み経路の調査と高速化（Sonnet、`docs/research/g3-read-path.md`）
- 主な発見：**CMD18・DMA・4 ビット・24 MHz は既定のビルドですでに使われている**（`ide.rs:1858` `fill_cd_read_buf_raw` → `hsmci.rs:891` `read_blocks_dma`、7 セクタ（2048 B）または 5 セクタ（2352 B）ごとに CMD18＋CMD12、`sdcard.rs:167-173`）。High-Speed（CMD6）は未使用。
  エクステントの表が無いトラックは `embedded_sdmmc` 経由で 512 B ごとに CMD17、チャンクごとにファイルを開き直す（1 セクタあたり 4〜5 回、未対処）。`CD_READ_BUF` は SRAM1 の 14 KB で残り 2 KB、2 つ目のバッファは置けない。FPGA の読み出し FIFO は 4096 語。
- 時間の内訳（コードからの推定、未測定）：**DMA の CD_READ は、最後の書き込みの時点で FIFO が空でない限り最低 100 ms 待ってから完了する**（`ide.rs:2561-2571`）。ほぼ毎回、約 2 ms の転送に約 100 ms が加わる。
  SD 読み取りと FIFO への書き込みは直列で、持続 約 5.5 MB/s（2352 B なら 約 4.8 MB/s）。各要求の最初のチャンクで 1.1〜1.7 ms。
- 実装（すべて既定ではオフ、`sd-fast` で3つとも）：`fast-complete`（FIFO が空になったのを見たら 100 ms の下限を免除、ホストが読み始めなければ従来どおり待つ。リスク中：完了のタイミングは実機で壊れた前歴あり）、
  `sd-multiblock`（連続する CD_READ の後、次の範囲を空いたバッファに先読み、完了と INTRQ の後に実行。リスク低）、`sd-highspeed`（CMD6 で 48 MHz、20 ブロック×16 回を 24 MHz の基準と比較、失敗したら 24 MHz に戻る。リスク中：48 MHz での配線が未知）。
  新しいクレート `common/sdfast`（先読みの予測と CMD6 の解析、テスト 14 件）。CI の `host-tests` に追加（Opus）。
- 既定のビルドは不変：HEAD と機能オフのビルドで 2E・v60（ログなし）は SHA-256 が一致、4E（defmt あり）はサイズ同じで defmt のログ ID の並びだけ差。`sd-fast` で +1.4〜2.2 KB、RAM +56 B。`resident,sd-fast` もビルド成功。
- 未実装：SD 読み取りと FIFO 書き込みの重ね合わせ（約 +50 %、設計は文書の §8）。RAM、`cdda_task` との HSMCI/DMAC の排他、FIFO のタイミングの実測が先。
- 実機で測る順番：(1) 100 ms の下限（既定と `fast-complete` の CD_READ の所要時間、IP.BIN と 1ST_READ.BIN で起動できること）、(2) `sd-bench` を 24 MHz と `sd-highspeed` で、(3) 1ST_READ.BIN 572 セクタの読み込み時間、(4) 先読みの当たり、(5) FIFO の水位でどちらが律速か。
- 次：`fast-complete` と `enable_high_speed` は書き込む前にレビューが必要 → Fable にレビューを依頼。
- 信頼度：構造はコードで確認済み、時間は推定。実機では未検証。

### R73 G3-4 の高速化機能のレビュー（Fable、コードの読解のみ）
- 結論：先読みと `fast-complete` の条件は論理的には妥当。**`sd-highspeed` はこのまま書き込んではいけない**（検証がデータの CRC エラーを見られない）。
- 必須：
  - **M1** `hsmci.rs:940-986` `read_blocks_dma`：SR の DCRCE/DTOE（ビット 21/22）は読むと消えるのに、`xfrdone` 待ちのループ（940）と CMD12 の `cmdrdy` 待ち（961）が SR を読んで捨て、最後の `h.sr.read()`（979）では消えている。`FERRCTRL=1` で OVRE/UNRE も同様。CMD18 の応答エラー（RTOE/RCRCE）も未確認。
    新しい `read_short_block`（1116-1123）も同じ。→ `enable_high_speed`（`sdcard.rs:259-268`）の `.is_err()` はタイムアウトしか捕まえず、比較は LBA 0 の 0〜7 ブロック（MBR とほぼゼロ）だけ、8〜19 は読むだけで比較しない。
    48 MHz がぎりぎりの配線でも検証を通り、実行中にゲームのデータが黙って壊れる。**既定のビルドの読み取りでも CRC エラーを見落としている**（データシートの「読むと消える」は Fable の記憶。要確認）。
    → 各ポーリングの SR を OR で貯めて判定（既定のバイナリが変わるので別コミット）、検証は情報量の多いデータで全ブロック・より長く、HS で最初のデータエラーが出たら 24 MHz に落として再試行。
- 推奨：
  - S1 `fast-complete`（`ide.rs:2576-2591`）：FPGA の `read_fifo.level` を SMC が非同期に1回読むだけなので、2のべき乗の境目（0x400→0x3FF）で値が裂けて 0 に見えうる（推定 約 1e-5/回）。誤って 0 を見ると、Holly が読んでいる最中に DMA を止めて完了 → 短い/壊れた読み取り。→ 0 を2回続けて見る。
    （確認済み：pop はホストが DIOR を離したときなので、0 なら最後の語はホストに渡っている。水位はデバイスごと。）
  - S2 `peak` が 0 から始まる（`ide.rs:2575`）：最初の標本の前にホストが FIFO を空にすると `pulled` が立たず 100 ms と BSY を払う（既定のビルドにもある競合で、BIOS のソフトリセットの原因と注記されている）。→ `level_after_prime` で初期化。100 ms の下限は最初の取り込み 398ec7d7 由来で、FIFO を満たした後は理屈上不要。4 セクタ以下の読み取りが 1 ms 未満で完了するのは実機で未経験。
  - S3 HS の取り消しを確かめていない（`sdcard.rs:274-283`）：タイムアウトで CMD12 なしに戻るとカードはデータ状態のままで CMD6 は不正、以後の読み取りが全部失敗。→ CMD12、CMD13 で tran を確認、24 MHz で読み直し、駄目なら HS なしで初期化し直す。
  - S4 HS の検証は書き込み方向を試していない（HSMODE はホストの出力エッジを変える）。G2 の CMD25 の書き込みが 48 MHz で未検証のまま走る。→ 書き込みは 24 MHz に落とすか実機で書き込み試験。
  - S5 先読みは止められないブロッキングの SD 読み取りで、次のコマンド（ほかのコマンドやセカンダリの ATA デバイスも）を 1〜2 ms、悪ければ秒単位で遅らせ、失敗や中断した転送の後でも走る。→ `stream_from_sd` の成功時だけ、相手のデバイスのコマンド待ちも確認、CDDA の再生中は控える。
- 注記：先読みのキャッシュの正しさは問題なし（同じエグゼキュータで同期、マウント・0x52・ボタン・取り出し・WSESSION_BEGIN・ディスクの読み書きで無効化）。**既存の隙間**：ディスクへの書き込みが失敗・リセットで途中終了すると無効化が飛ばされる（`ide.rs:3506-3516`）→ 書き込みの開始時に無効化する。
  CMD6 の引数・状態のオフセット・順序（カード→HSMODE→クロック）は正しい。MCK 96 MHz で CLKDIV=0 → 48 MHz。
- 対応：警告掃除（P3、同じファイルを編集中）が終わってから修正を割り当てる。M1 は既定のビルドにも効くので優先。
- 信頼度：コードの読解（確認済み）、データシートの挙動は記憶（要確認）。

### R74 P3 警告掃除（Sonnet）
- 結論：`opengdemu` の警告 12 件（`dead_code` 11、`unreachable_code` 1）を5種類のビルド（4E・2E・v60・`resident`・`sd-fast`）すべてで 0 に。`embassy-atsam3` は元々 0。
  **フラッシュの内容は5種類ともバイト単位で同一**（`DEFMT_LOG=off`、`llvm-objcopy -O binary` の `cmp` と SHA-256。R4 の 60 バイト差より良い）。
- 方法：`main.rs` の `defmt::panic!` の後の到達しない `loop{}` を削除。残りは削除せず項目単位の `#[allow(dead_code)]`（`GdiError` の変体を消すと defmt の `Format` の番号がずれるため。`blockdev.rs` の `LbaOffset`、`gdi.rs` の `read_ip_header` ほか、`ide.rs` の `assert_intrq` ほか）。
- 残る出力：自動生成の `atsam3u4e-pac` の「lifetime elided」3,122 行（範囲外として未対処）。死んだコードの塊の削除は、defmt ありのビルドでの比較が要るので別の作業。

### R75 R73 の指摘の修正（Sonnet）：HSMCI のエラーの取りこぼし、高速化機能の安全策
- データシート（スクラッチパッドの `sam3u.txt`）：DCRCE（ビット 21、36539 行）・DTOE（22、36544 行）・BLKOVRE（24、36551 行）は「HSMCI_SR を読むと消える」。OVRE（30）・UNRE（31）は `FERRCTRL=1`（`init` が設定）で読むと消える。
  → **R73 の M1 は正しい**（既定のビルドでも DCRCE/DTOE を取りこぼしていた）。**R73 の訂正**：RINDE・RDIRE・RCRCE・RENDE・RTOE（36513-36535 行）は CMDR を書くと消える（読んでも消えない）ので、CMD18 の応答エラーは CMD12 を送る前に見れば残っている。
- 修正：
  - M1（`hsmci.rs`、既定のバイナリが変わる）：すべての SR のポーリングを OR で貯めて判定（`read_block_raw`・`read_block_dma_finish`・`read_blocks_dma_raw`・`read_short_block`・`write_block`・`MultiWrite`）。CMD18 の応答エラーを CMD12 の前に、CMD12 の RTOE も確認。
    エラー時は DMAC のチャンネルを止めて HSMCI をリセットしてから必ず CMD12（以前はチャンネルを止めず、次の読み取りが `ena1` で永久に回っていた）。BLKOVRE は誤検出を避けて対象外。呼び出し側は変更不要（GD-ROM の経路はファイルシステム経由に戻る）。
  - `read_block`・`read_blocks_dma` は `CrcError` のとき1回だけ再試行する包み（既定のバイナリが変わる。タイムアウトは再試行しない）。
  - 2（`fast-complete`）：`peak` を `level_after_prime` から、下限の免除には `pulled` と 1 ms 間隔で 0 を2回続けて見ることが必要。
  - 3・4（`sdcard.rs` の `mod hs`）：確認モードの結果が 1 であること、基準はカード上の 48 か所から選んだ情報量の多い 14 ブロックの窓を最大4つ（24 MHz で2回同じに読めるもの）、48 MHz で各窓を 48 回（約 1.3 MB）読んで全ブロックをハッシュで比較。
    取り消しは 24 MHz → CMD12 → CMD13 で tran → CMD6 で既定に戻す → HSMODE オフ → CMD6 の「変更なし」確認 → 24 MHz で読み直し、どこかで失敗したら識別モードからやり直して HS なしで初期化。実行中に `CrcError` が出たら 24 MHz に落として再読（カードは HS のまま、R73 の「HS のまま 24 MHz」）。
  - 5：HS が有効なときは書き込みの間だけ 24 MHz に下げる。
  - 6：先読みは `STREAM_OK`（全部を準備・ホストが全部取った・完了を出した）のときだけ、相手のデバイスにコマンドがあるときと CDDA の再生中は行わない。
  - 7：ディスクへの書き込みの**開始時**に CD 読み取りキャッシュを無効化（既定のバイナリが変わる）。
  - `common/sdfast` のテスト 22 件（14 → 22）。`g3-read-path.md` を更新。
- サイズ（`DEFMT_LOG=off` の text）：4E 既定 119,836（+1,028）、2E 既定 119,848（+1,028）、v60 既定 66,220（+964）、2E `resident,sd-fast` 121,108（アプリ領域 122,880 に対して残り 1.7 KB）。12 種類のビルドすべて成功、警告なし。
- **実機で最初に見ること**：M1 で今まで黙っていたエラーが出るようになる。既定のビルドで PIO の OVRE が誤って出ないか、G2 の書き込みの終わりに UNRE/OVRE が誤って出て書き込みが失敗しないか。48 MHz の検証が通るか（起動時に約 0.3 秒の見積もり）。
- コミット：M1 の部分は同じ関数の中で他の変更と入り組んでいて、対話的な `git add -p` はこの環境で使えないため、1つのコミットにした（どれが既定のバイナリを変えるかはこの項目のとおり）。
- 信頼度：データシート（一次資料）とビルド・ホストテスト（確認済み）。実機では未検証。

### R76 クレート名の変更 `opengdemu` → `netgd`（Haiku、Opus が残りの箇所を確認）
- 結論：`git mv mcu/opengdemu mcu/netgd`、パッケージ名とバイナリ名を `netgd` に（ELF は `target/thumbv7m-none-eabi/release/netgd`）。CI（成果物名 `netgd-elf`）、README・INSTALL、ツール（fwimage・netgd-expect・netgd-fwupd・netgd-recv）、docs（LOG.md は履歴なので旧名のまま）のパスを更新。CLAUDE.md と PLAN.md は Opus が更新。
- 残した旧名（意図的）：IDENTIFY の機種名 `"OpenGDEMU SD Disk"`・`"OpenGDEMU GD-ROM"`、ATA のシリアル `OPENGDEMU0000000000`、`OGDM_IMAGE_CTL`、SD の `OPENGDEMU.CFG`、FPGA のファイル名（`OpenGDEMU.rbf` ほか）、上流へのリンク、リポジトリのフォルダ名。
  `netgd-fwupd` の機種名の確認（`fwcore.c:318`）は `OPENGDEMU` と `NETGD` の両方を受け付け、テスト済み（古いファームの基板も更新できる）。
- 確認：`mcu/netgd` で 4E・2E・v60 のビルド成功、fwupdater 13 件（Windows 向け）、fwimage 33 件、netgd-recv（CI=true）、netgd-fwupd 984 項目すべて通過。Linux 向けの fwupdater は CI で確認する。

### R77 今すぐ進められるソフトの課題の並列割り当て（Opus）
- ユーザーの指示「今すぐ進められるソフトの課題を並列処理して進めて」により割り当て（2026-11-20 夜）。
  - Sonnet：ファームの長いファイル名（LFN）のトラックへの対応と、エクステントの表が無いトラックの遅い経路（R65・R72）。`mcu/netgd` のファイルシステム層。
  - Sonnet：`netgd-recv` の `f_expand` を、まとめ読みで連続した空き領域を探す方式に（R68）。
  - Sonnet：2E のフラッシュの使い道の調査と削減案（`docs/research/flash-budget-2e.md`、コードは変えない）。
  - Fable：常駐部とアプリの引き渡しの取り決め（ウォッチドッグ、クロック、GPBR、4E のビットストリームの CRC、版の番号など。R59・R60・R61・R75）。
  - Sonnet：CDI のセッション3つ以上とプリギャップの扱い（R71、`common/discimg` だけ）。
- 後回し：使われていないコードの削除（R74、ファームの作業と同じファイル）。

### R78 CDI のセッション3つ以上とプリギャップ（Sonnet、R71 の残り）
- 結論：(1) `TrackDesc` に `session: u8`（1 から、GDI は 0）を追加し、`parse_info` が記述子の順に設定。トラックにセッション番号があれば、CDI の REQ_SES(n) は n ≥ 2 でセッション n 自身の最初のトラックと FAD を返す（起動領域は従来どおり最後のセッションの最初のトラック）。
  `req_ses_reply` の形は不変。全トラックがセッション 0 なら従来の動作（ファームの `Track` はまだ `session()` を実装していないので、**ファームは従来の動作のまま**）。
  (2) **R71 の FAD の疑いは問題なし**：075b3b30 で `parse_info`（`src/cdi.rs:137-166`）が最初のデータの LBA を `start_lba + pregap - 150` と計算しているので、`data_lba + 150` = `start_lba + pregap` で Flycast の `StartFAD` と同じ（Flycast `core/imgread/cdi.cpp` の `cdi_parse`、一次資料・抜粋）。
  (3) `mcu/netgd/src/gdi.rs:894` の `read_ip_header` は**使われていない**（定義だけ）。起動は `prefetch_ip_bin`（`ide.rs:2392`）が `boot_area_lba` を使い、CDI は `cdi_boot_area_lba` 経由で正しい。
- テスト：`cdi_sessions.rs` に4件（3セッションの中間、中間セッションに複数トラック、セッション番号なしの代替動作、変わったプリギャップ 150/0/300 での LBA・REQ_SES・TOC の FAD）。`discimg` 全通過、netgd-expect 10 件（1 skip）。
- 残り：ファームの `Track` に `session` を足して `session()` を実装する（1 トラック 1 バイト、99 トラックの領域の RAM を確認してから。ファームのファイルシステムの作業の後で）。

### R79 常駐部とアプリの引き渡しの取り決め（Fable、`docs/design/resident-app-contract.md`、世代 1）
- 結論（主なもの）：
  1. **常駐部は `WDT_MR` を書かない**（一度しか書けず、リセット後は約 16 秒で動いている。データシート §14.3・§14.4.2）。復旧中は `WDT_CR`（0xA5000001）で定期的に巻き戻す。常駐部が WDDIS を書くと「永久にウォッチドッグなし」がロック領域に凍結されるため。`fw-bootloader.md` §2-3 の「復旧に入るとき WDT を止める」を覆す。
  2. 通常・復旧後・復旧失敗で旧アプリへの3経路とも、1つの `handoff()` で同じ状態にしてジャンプ（FWS を 4 に戻す、書き込み中だけ 6、クロックは `clocks.rs:102-117` の確認と同じ、PIO はリセット状態、HSMCI はリセットしてクロック停止、SysTick 停止、割り込みは一度も許可しない、FPGA のピン・PCK0・SMC・DMAC・UART・SRAM1 には触らない）。
  3. **GPBR1 を常駐部→アプリの起動報告に使うのは必須**：無いと「FPGA が失敗 → アプリが復旧を要求 → 常駐部は同じイメージなので書かない → また失敗」の無限ループ。報告の REQ ビットが立っていたらアプリは再要求しない。GPBR0 は SD に触る前に常駐部が消す（R61）。
  4. 記述子の版 1 は永久に凍結（常駐部は他の版を拒否、`bootcore/src/app.rs:74`）。新しい欄はアプリ側の拡張ブロック `"NGAX"`（+0x120、`_stext` を +0x140 に）。
  5. 4E のビットストリームの検査は常駐部に入れない。推奨 V3：プレーン1のイメージの末尾に CRC-32、アプリが拡張ブロックの期待値と比較（起動時の費用ほぼ 0）。
  6. 版：0x00081FF0 に 16 バイトの情報ブロック（`"NGRS"`、インターフェースの世代、フラグ、常駐部の版、8 KB 全体の CRC）。アプリは `52 00` の「ブートローダの版」（今は 0.0.0、`ide.rs:2336-2343`）で報告。
  7. 毎回の起動で GLB → SLB 0 は未設定のときだけ（FWS=6）→ GLB で確認、ロックに失敗しても起動は続け、結果を GPBR1 に。
- 既存コードの問題：更新プログラムのリセットが `AIRCR.SYSRESETREQ`（`mcu/fwupdater/src/main.rs:453-459`）で、周辺がリセットされるか不明 → 常駐部はリセット直後の状態を仮定しない、`RSTC_CR = 0xA5000005` に統一を推奨。
  ボタンのデバウンスで毎回 40 ms（`boot.rs:46-48`）→ 1回読んで押されているときだけ残り2回。`resident` のビルドに使えない形式2の更新プログラム（2,188 B）がまだ入っている → `cfg` で外せば 2E で約 2.2 KB 戻る（残り 1.7 KB）。
  `NAME_BITSTREAM` が `bootcore/src/fat.rs:70` に残っている（ロック前に削除）。
- オーナーの判断 E1〜E9（推奨）：E1 巻き戻しのみ／E2 `handoff()`／E3 GPBR1 と情報ブロックを世代 1 に入れる／E4 V3（優先度低）／E5 `"NGAX"` を今追加／E6 LED・ボタンのピンが分かる前に 6.0 の常駐部をロックしない／E7 `RSTC_CR` に統一／E8 LED は D6 と一緒に／E9 `resident` のビルドから形式2の更新プログラムを今外す。
- 実機の確認：H8〜H13（SYSRESETREQ 後の周辺の状態、GLB/SLB の時間、GPBR の電源投入時の値ほか）。
- 信頼度：コードは直接確認、データシートは一次資料、時間・バイト数は推定。何もビルド・実行していない。

### R80 `netgd-recv` の `f_expand` をまとめ読みの空き領域探しに（Sonnet、R68 の残りへの対応）
- 結論：マウント時の `scan_fat` で、長い空き領域の上位 64 個（開始・長さ、512 B）と、表から漏れた最長の領域を記録。`ngfs_alloc_file` は表から最も合う領域を選び、その FAT を 256 セクタずつ2回読み＋CRC で確かめて、本当に空いている連続領域を見つける。
  そのうえで `g_fs.last_clst` をその直前に設定して普通の `f_expand` を呼ぶ（R0.15b の `f_expand` は `last_clst` から探す、`ff.c:5643`）。割り当て自体は FatFs が行い、自前で FAT を書かないので重なりや空き数のずれは起きない。`FF_FS_NOFSINFO=1` は不変。
  候補が無く、スキャン後に何も解放されていなければ、FAT に触らずに EFRAG。解放があった（上書き・削除で「古い」印）なら、進捗つき（`NGD:ALLOC pct=NN`、最後に `fat_sectors`・`ms`）で1回だけ全体を読み直して再試行。
- 根拠（模擬ディスク 400,000 セクタ、512 B クラスタ、FAT 3,061 セクタ。マウント以外の読み取りコマンド数）：FAT の 85 % の位置に領域 5,408 → 242、ほぼ満杯で EFRAG 6,230 → 138。
  テスト 41 件（新規 8：ボリューム末尾ちょうどの領域、1 クラスタ足りない、検証の読み取りでのビット化けは +2 コマンドで回復、持続するビット化けは EIO、満杯のカードへの上書きは1回の読み直しで発見、`fatcheck.py` で連続性と整合性を確認）。
  Windows quick 33 秒・full 44 秒、WSL 警告 0・quick 14 秒・full 17 秒。
- 残り：表を使い切る経路（64 回超の割り当て）と代替の経路は直接テストしていない。ヒントの位置で表が間違っている（ビット化け・破損）と `f_expand` は FAT を一周しうる（`ff.c` を変えずには制限できない）。
  700 MB・32 KiB クラスタのファイルで `f_expand` と `check_contiguous` がそれぞれ約 340 コマンド。実機では 256 セクタの読み取りが通ること（R68 と同じ前提）と、`MOUNT`・`ALLOC` の `ms=` を見る。

### R81 2E のフラッシュの使い道と削減案（Sonnet、`docs/research/flash-budget-2e.md`、コードは未変更）
- 基準（aa688ba2、`DEFMT_LOG=off`、`resident`、イメージ＝bin を 512 B に丸め CRC 込み、アプリ領域 122,880 B）：2E v5.5 118,272、2E v5.5＋`sd-fast` 121,344（**残り 1,536 B**）、v60 64,512、v60＋`sd-fast` 67,584。2E v5.5 は Cyclone II のビットストリーム（LZMA 49,629 B）を埋め込み、v60 は無し（ローダー＋LZMA は約 4 KB）。
  CI は v60 resident だけを `DEFMT_LOG=off` でビルドし、2E v5.5 のビルドは無い。2E を info でビルドすると約 36 KB あふれる。CRC 表の重複なし、`core::fmt` なし、R74 の死んだコードは LTO で既に 0 B。
- 削減（2E v5.5 / v60、イメージのバイト）：(1) `main.rs:174` の起動時のデバッグ一覧 `list_root_dir(dev)` を外す −2,560 / −2,048〜−2,560（リスクなし、起動も速くなる。ログなしでもカードをマウントして2階層を歩いていた）、
  (2) `opt-level="z"` 約 −7.5 KB（速度は未測定。IDE の応答・FIFO・CDDA・LZMA に効くので実機で比べてから。`netgd` だけ `z` で熱いクレートは `s` のままなら −7,144）、(3) ASCII の `trim` の共用 −508 / −576。1+2+3 で 2E v5.5＋`sd-fast` は 110,592（**空き 12,288 B**）。
  `sd-fast` の費用：`sd-multiblock` +1,024、`sd-highspeed` +2,048。`DEFMT_LOG` は v60 で error +796・warn +7,304・info +14,816。`embedded_sdmmc` を自前の `fat.rs` に置き換えると −4〜−7 KB（見積もり、作業は大きい、LFN の作業の後で判断）。
- 埋め込みの AG16K のビットストリームの上限（LZMA）：今のまま 54,436（伸びしろ 8 KB で 46,244）、1+2 で 63,652（55,460）、`sd-fast` ありで 1+2 なら 61,092（52,900）。→ **Supra の実サイズが約 53 KB 以下なら、1+2 を入れたうえで埋め込みが現実的**。SD 方式ならフラッシュは制約にならない（R66 の結論は不変）。
- 推奨：1 を今入れる、2 は実機で速度を比べてから、`embedded_sdmmc` の置き換えは LFN の後、CI に `sam3u2e,resident,sd-fast`（`DEFMT_LOG=off`）を追加、2E の配布は `DEFMT_LOG=off`。
- 対応：1 と CI の追加は、取り決めの実装（`main.rs` を触る）が終わってから入れる。
- 信頼度：サイズはビルドで確認済み、速度は未測定。Opus の検証なし（報告とファイルを確認）。

### R82 ファームの長いファイル名（LFN）とエクステントの表に入らないトラック（Sonnet、R65・R72 への対応）
- 結論：新しいクレート `common/fatmap`（no_std、テスト 47 件）。`lfn.rs` の `LfnMatcher` は 32 バイトのディレクトリ項目を順に受け取り、長い名前を組み立てずに部分ごとに比較（RAM 約 80 B、セクタ・クラスタをまたいでよい）。
  順序番号の連続・0x40 の開始・各部分のチェックサムと 8.3 項目の一致を確認し、削除済み・孤立・不正な項目を無視。ASCII の A-Z は大文字小文字を区別しない、非 ASCII は完全一致（GDI の名前は UTF-8 として解釈、だめなら Latin-1）。
  `extent.rs` はクラスタの連鎖を連続領域に変換（プールが一杯なら続きから再開できる）、`Window` は読んでいる位置の周りの領域を必要に応じて補充。`Extent` を 12 → 8 バイトに。
- ファーム：`fat.rs` の `lookup(…, Key::Short | Key::Long, buf)` に1本化。`gdi.rs` の `PoolSink::track_file` が GDI の解析中に 8.3 でない名前を FAT32 の別名（`TRACK0~1.BIN` など）に解決して `Track::filename` に入れる → サイズの取得・エクステント・読み取りは別名を使うだけで不変。
  CDI と画像の発見は元々ディレクトリ項目から名前を取っていて対応済み、`GDEMU.INI`・`GDEMU.CFG` は固定の 8.3。
- エクステントの表に入らない原因：共有の 96 個のプールを先着順で使い、入らないファイルは丸ごと表なしになっていた。対策は feature `lazy-extents`（既定と board-v60 でオン、約 1.1 KB）：入らないトラックは窓を使って必要な分だけ連鎖を辿る。
  `embedded-sdmmc` 0.9 の `File::read` は 1 ブロックずつなので「開いたまま複数ブロック」は不可。模型では、32 KB クラスタで平均 100 クラスタの断片だと 1.2 GB のトラックで約 383 個（`g3-read-path.md` §11）。
- サイズ（`DEFMT_LOG=off` の text）：4E 既定 119,848 → 122,736（+2,888）、2E +2,888、v60 66,232 → 69,124、bss +328 B。**2E `resident,sd-fast` は 640 B あふれてリンクできない**（`lazy-extents` オフでも）。
  → アプリ側の取り決めの実装で `resident` から形式2の更新プログラム（約 2.2 KB）を外すのと、R81 の `list_root_dir` の削除（約 2.5 KB）で戻る見込み。CI は 2E `resident,sd-fast` をビルドしていないので CI は落ちないが、R81 の推奨どおり追加する。
- 残り：GDI の解析は名前を 32 バイトで切る（`discimg` の `TrackDesc::filename: String<32>`）ので、それより長い名前はまだ `Parse` で失敗する。2つの「表なし」ファイルを交互に読むと窓を作り直し続ける、後ろへのシークは連鎖を最初から辿る、窓の作り直しが CDDA のタイミングに入る。
- 実機：`Track 01.bin` 形式の名前のカードで IP.BIN と 1ST_READ が起動するか、多数のクラスタにまたがる実際の VFAT ディレクトリ、わざと断片化したトラックでの速度・後ろへのシーク・CDDA。
- コミット：`ide.rs` などをアプリ側の取り決めの作業と共有しているため、そちらが終わってからまとめてコミットする。

### R83 取り決めの常駐部側の実装（Sonnet、B1〜B9・F1〜F3）
- 結論：`mcu/bootcore`：`boot.rs` に GPBR1 の起動報告（目印 `0x4EB1`、`REPORT_BTN/REQ/WROTE/LOCKED/SLB/UNSEALED`、結果コード 0〜9、`Report::parse`、規則 X6 の `request_allowed`）、ロックの手順（`lock_step`・`lock_report`・`lock_resident`）。
  新しい `info.rs`（情報ブロック `"NGRS"` at 0x00081FF0、`IFACE_GEN = 1`、フラグ、8 KB 全体の CRC は末尾 4 B）。`app.rs` に拡張ブロック `"NGAX"`（+0x120、32 B、`min_gen`・`bs_stamp`）と `DESC_VERSION` は永久に 1 の明記。`part.rs` にクロックの定数（N3 用）。
  `Flash` トレイトに `set_fws`・`slb`（**実装側には破壊的な変更**）、`ewp_page` は FWS=6 で書いて 4 に戻す（エラー時も）。ウォッチドッグの巻き戻しの義務をトレイトの説明に。`NAME_BITSTREAM` を削除。ボタンは1回読んで押されているときだけ残り2回。
- `tools/fwimage`：FORMAT.md に「常駐部とアプリの取り決め」の節（NGAX、V3、情報ブロック、GPBR0/1、起動の手順、クロックの定数、`Flash` の義務、凍結されるもの、F5 の TODO）。`fwimage.py` に `seal-resident`、`inspect` が常駐部のバイナリを読める、`build`/`seal` が `.bs_crc` と `bs_stamp` を埋めて組み合わせを照合。
  共通ベクタ `report.txt`・`info.txt`・`ax.txt` を追加（fwimage と bootcore の両方が読む）、既存のベクタは再生成しても同一。
- テスト：bootcore 133 件（新規 34：FWS の模型＝EWP/SLB は FWS=6 のときだけ・FWS=6 のままの読み取りは違反、ウォッチドッグの巻き戻し間隔の上限＝最悪 254,008 バイト（上限 262,144、約 0.26 秒）、
  常駐部の流れの模型 20 件＝GPBR0 はカードに触る前に消す・常に復旧を求めるアプリでもリセットは1回だけ・全 EWP での電源断 約 330 通りが2回の起動で収束、ロックの手順＝SLB は初回だけ・開発用はロックしない・SLB が CLB に化けても次の起動で直る）。fwimage 48 件（2 skip）。
- サイズ：`sizeprobe` 6,104 → 6,674 B（+570 B、ハードウェアの仮の実装を含むので多めに出ている）。
- 注記：GLB が失敗すると `lock_bits` は全部 1 を返すので「ロック済み」に見え SLB は試さない（書き込みの安全のため、ただし壊れた GLB とロック済みを区別できない）。`sim.rs` は試験用で S3 の常駐部ではない。
  アプリの先頭ページを消した後にカードの読み取りが失敗すると有効なアプリが無くなり、常駐部はカードを待ち続ける（報告は書かない）。
- 信頼度：ホストテストで確認済み。実際の FWS・ウォッチドッグの動作は実機で未確認。

### R84 取り決めのアプリ側の実装（Sonnet、N1〜N9）と起動時の一覧の削除（Opus）
- 結論：`mcu/netgd/src/resident.rs`（`resident` のときだけ）：`boot_report()`（GPBR1）、`request_allowed()`、`request_recovery()`（割り込み禁止 → GPBR0 に `GPBR_RECOVER_MAGIC` → `RSTC_CR = 0xA5000005`、SYSRESETREQ は使わない）、`resident_info()`（0x81FF0）、`log_boot()`、`bitstream_stamp_ok()`。
  `ide.rs`：OGDM の版の応答のバイト 6・7 に世代とフラグ、`52 00` の先頭の語に常駐部の版（BCD）。**2E では `52 00` の版の語を省いた（約 80 B、フラッシュが足りないため、従来どおり 0.0.0）**。
  N3：クロックの定数を `bootcore::part` から取る（`embassy-atsam3` の `clocks.rs`・`efc.rs`・`lib.rs`、`netgd` の `main.rs`・`cyclone.rs`。両クレートが `bootcore` に依存）。N4：`.app_ax`（32 B、+0x120）、`_stext` を +0x140、ASSERT。
  N5：`resident` のビルドでは形式2の更新プログラムをソースレベルで外し、`build.rs` もビルドしない。N6（V3、4E）：プレーン1の末尾に `.bs_crc`、不一致なら復旧を1回要求、拒否されたら LED 10 回点滅を繰り返す（番号は仮）。N7・N8 はコメント、N9 は S5 で。
- **契約の前提の誤り**：N5 で約 2.2 KB 戻るはずだったが、元々 LLVM が `ARMED` を偽に畳んで更新プログラムは消えていて、**フラッシュは戻らない**。
- **bootcore への指摘**：`request_allowed(None)` が true を返すので、常駐部が無い（プローブで起動した）アプリが復旧を求めると同じアプリに戻り続ける → アプリ側は `report.is_some() && …` にした。bootcore 側の変更かコメントの修正を検討。
- 既定のビルド：`bootcore` への依存でクレートのハッシュが変わり関数の並びが動くが、各セクションの大きさと関数ごとの命令列は同一（4E は1関数の位置だけ）。`resident` の変更は既定のビルドでは `cfg` で消える。
- 封印：4E・2E・v60 の `resident` を `fwimage seal` → `check_sealed_elf` で OK、4E の `bs_stamp` がプレーン1の末尾 4 B と一致。
- **Opus の追加**：R81 の推奨 1 として `main.rs` の起動時の `list_root_dir` を feature `sd-list` の裏に（既定でオフ、約 2.5 KB と起動時間を節約）。長いファイル名（R82）と合わせて 2E `resident,sd-fast` がフラッシュに収まるかを確認する。
- 実機：常駐部からの引き渡しの状態（H8・H10・H11）、RSTC のリセットで GPBR0 が残るか、V3 の不一致の経路、実際の常駐部の下での `52 00` と OGDM の応答、電源投入後の GPBR の値。

### R85 R82 と R84 を合わせたビルドの確認（Opus）
- 長いファイル名（R82）・取り決めのアプリ側（R84）・`sd-list` の切り出しを合わせた作業ツリーで、9 種類すべてリンク成功（`DEFMT_LOG=off` の text）：
  4E 120,284／2E 120,296／v60 66,724／4E resident 118,656／2E resident 118,528／v60 resident 64,608／**2E resident,sd-fast 122,112（R82 では 640 B あふれていたのが収まった）**／4E sd-fast 123,560／4E sd-list 122,736。
- `netgd` の警告は 0（`sd-list` の裏に `log_entry`・`sfn_label` も入れた）。残りの約 3,130 行は自動生成の PAC。
- CI に 2E `resident,sd-fast`（`DEFMT_LOG=off`）のビルドを追加（R81 の推奨。いちばん余裕の無い組み合わせを最初に検出する）。
- 注：2E `resident,sd-fast` の text は 122,112 で、イメージ（512 B 丸め・CRC 込み）の空きはごくわずか。次に機能を足すときは R81 の `opt-level="z"` などが要る。

### R86 小さな残り3つ（Sonnet）：GDI の名前の上限、ファームのトラックのセッション番号、`request_allowed(None)`
- (1) GDI の名前の上限を 32 → **128 バイト**（`discimg::MAX_NAME`）。255 にしなかったのは、ファームが長い名前の照合中に名前を約5回持つため（128 で約 650 B、255 だと約 1.3 KB のスタック。2E の SRAM0 は約 8 KB 空き）。
  超えたら新しい `discimg::Error::NameTooLong`（ファームでは `BadFilename`）。`Track::filename` は 8.3 の別名のままで、99 トラックの領域 `TRACKS` は 0xC64 B で不変。Redump 形式の長い名前のテスト、128/129 の境界、255 文字の VFAT 名の照合を追加。
- (2) ファームの `Track` に `session: u8`（構造体の末尾の詰め物に入り RAM 増加 0）と `TrackInfo::session()` → セッション3つ以上の CDI の REQ_SES(n) がファームでも有効（R78 の残り）。
- (3) `bootcore::boot::request_allowed(None)` を **false** に（常駐部が無いと復旧の要求でループするため。R84 の指摘）。FORMAT.md の X6、`resident-app-contract.md` §3-2、`resident.rs` を更新。
- 確認：discimg・fatmap・bootcore・fwimage（2 skip）・netgd-expect（1 skip）すべて通過。ファーム text：4E 120,360、2E 120,372、v60 66,796、**2E resident,sd-fast 122,120（512 B 丸めと CRC を入れて残り約 244 B）**。
- 注：`link/*.x` の「スタックは約 2 KB」のコメントが古い（実際は約 8 KB 空き）。

### R87 成果物の Google Drive への配置（Opus）
- ユーザーの指示「成果物は Google Drive にも UP して」により、コミット 35285878（CI の Build and Test・KallistiOS とも成功）の成果物を、ユーザーの Drive の新しいフォルダ `NetGD` に置いた（非公開、共有設定は変えていない）。
  - `firmware/`：`netgd-v55-4e`・`netgd-v55-2e`・`netgd-v60-2e-nobitstream` の `.bin` と `.elf`（`DEFMT_LOG=off` のリリースビルド、このPCでビルド）。resident 版は常駐部本体が未完成のため入れていない。
  - `dreamcast/`：`netgd-recv.elf`・`netgd-fwupd.elf`・`gdprobe.elf`（KOS の CI 実行 44717854323 の成果物 `dreamcast-elfs`）。
  - `docs/`：README.md・PLAN.md・LOG.md・user-tasks.html。最上位に `はじめに読む.txt`（各ファイルの説明、実機未検証、書き込む前に純正ファームをバックアップすること）。
- Drive の 4E の .bin は Drive の判定で種類が別の表示になったが、内容（573,920 B）はそのまま。
- 以後の更新：Drive は自動では同期しない。新しい版を置くときは同じフォルダに上書き（またはコミット名の付いたサブフォルダ）にする。

### R88 実機なしでできる残りの作業（Opus 統括。Fable：`read_ip_header` と `trim`、Sonnet：コメント、Opus：PLAN）
- 問い：実機・Supra を待たずに今できるソフトの課題は何か、それを片づける。
- (1) **PLAN.md を最新に**（Opus）：D-1 は R71・R78・R86 で修正済み、マウント時間は R68・R80 で対策済み、P3 は R74 で完了、G3-4 は `sd-fast` で実装済み、CI は 35285878 で全成功（R87）、と書き換え。「進行中」を「ソフト側の残り」に置き換えた。
- (2) **`read_ip_header` を起動領域の判定にそろえた**（Fable）：独自の「`start_lba >= 11700` を先に」の推定をやめ、新しい純粋関数 `discimg::atapi::ip_bin_candidates(tracks, boot_area_lba)`（起動領域以上のデータトラック → それ未満のデータトラック、音声は除く）を使う。
  旧と結果が変わるのは「セッション3つの CDI（データ 11700 / 28250）」と「データ＋データで2番目のセッションが 11500」の2例だけで、どちらも新しい第1候補は `prefetch_ip_bin` が読む LBA と一致。GDI は実在の盤では不変。
  **`read_ip_header` は呼び出し元が無い（`#[allow(dead_code)]`、LTO で消える）**ので、ファームの挙動とサイズは不変。`prefetch_ip_bin`（`ide.rs`）は元から `gdi.boot_area_lba` を使っている。テスト `cdi_sessions.rs` に5件（旧規則を補助関数として残し、一致と差を固定）。
- (3) **`trim` の共用**（Fable、`flash-budget-2e.md` の案 3）：`gamecfg::trim`（`#[inline(never)]`、空白と 0x09〜0x0D だけ）を `gamecfg` の全 `.trim()` と `gdi.rs:623` で使う。テスト3件。
  text：4E −200、2E −500、2E `resident,sd-fast` 122,120 → **121,624**（−496）、v60 `resident` −496。**挙動の差：全角スペース（U+3000）や U+00A0 を削らなくなる**。日本語で編集した `GAME.CFG`・`GDEMU.INI` の行の前後にあるとキーが一致しない（実機で1回確認したい）。
- (4) **古いコメント**（Sonnet、コメントのみ）：`ide_device.py` に `m.Case` と照合したスロット表（0〜31）を追加（「32〜127 は 0」は `mcu_out` の既定値に依存、未確認）。`ide.rs` の FIFO の深さのコメントを主 4096 語・副 1024 語に統一。
  `link/*.x` に実際のスタックの余裕を追記（`_stack_start - __sheap`、`llvm-nm`：2E 約 7.4 KB、4E 約 19 KB）。「約 2 KB のスタック」は実はリンカスクリプトではなく `cdi.rs:64`・`gdi.rs`・`systick.rs:18`・`ide.rs:2070`・`sdcard.rs` のコメントにあり、未修正（範囲外）。
  - 警告：`netgd`・`embassy-atsam3` の警告は3種類のビルドとも 0（PAC 以外）。R74 のとおりで直すものなし。
  - バイト同一性：`DEFMT_LOG=off` の2種類は同一。**既定（defmt あり）の 4E は `ide.rs` のコメント変更だけで 6 バイト変わった**（defmt の文字列番号の入れ替わりとみられる。推測、未確認）。動作には影響しないので受け入れた。
- 確認（Opus、合わせた状態）：`common/discimg`・`common/gamecfg` の `cargo test` 全通過、`cargo build --release`（4E）と `DEFMT_LOG=off --features sam3u2e,resident,sd-fast` 成功（text 121,624 / data 156）。Fable の報告：netgd-expect 10 件（1 skip）、v60 `resident` もリンク。Sonnet の報告：bootcore 全通過、`main.py` の再生成で `out/` 不変。
- 信頼度：ビルド・テストは確認済み。実機は未検証。Opus はコードの差分を確認（`gdi.rs`・`atapi.rs`）。
- 関連：`common/discimg/src/atapi.rs`、`common/discimg/tests/cdi_sessions.rs`、`common/gamecfg/src/{lib,ini}.rs`、`mcu/netgd/src/{gdi,ide}.rs`、`mcu/netgd/link/*.x`、`fpga/amaranth/hw/ide_device.py`、`docs/PLAN.md`。

### R89 Fable による全体のデバッグ（Fable×3、読むだけ。詳細は `docs/research/fable-debug-2026-11-20.md`）
- 問い：ユーザーの指示「fable で全体をデバッグ」。HEAD 84a4d180 で、実機なしに見つかるバグを領域別に探す（A ファームの読み込み経路、B 自己更新と起動、C G2 の書き込み経路）。リポジトリは変更なし。
- 結論：**基板を壊す種類のバグ（B）と、受信の中核のデータ破損（C）は見つからなかった。** 直すべき確認済みのものは次のとおり（重い順、詳細と直し方は別ファイル）。
  - A1 同じデバイスへの新しいコマンドで、複数チャンクの CD_READ・ディスク読みが止まらず、新しいコマンドの CDB・バイト数を上書きして 5〜10 秒遅れる（高〜中、コードと RTL から）。
  - C1 送り終わった `put` が `job.ngj` に残り、次の送信で前のイメージを消して送り直す（中〜高、使い捨てテストで確認）。
  - B1 `fwimage build --target 4e` が 2E の ELF を通す。今の 4E 基板に書くと SWD でしか戻せない（形式2で高）。
  - A2 DMA の CD_READ が途中の SD 失敗でも成功を返す。C3 v2・v3 の CDI を送れるがファームは v3.5 しか読めない。A3 日本語などの 8.3 別名の長い名前のトラックをマウントできない（中）。
  - A5 GDI のセクタサイズ 0 で 0 除算のパニック（既定のイメージなら毎回の起動で）。A4 起動時のマウント失敗で `MEDIA_PRESENT` が true のまま。B2 `sd_recover_ex` が FWS を入れずにプレーン1を読む。C2 古い `force.req` が残り保護が無効のまま。C4 ドライブをまたぐ `/pc/` のパスのずれ。A6 `sd-bench`・`fpga-diag` がコンパイルできない。A7 0xA0・0x08 の役割の確認なし。C7 壊れた FAT の値で LBA が桁あふれ。ほか低いもの多数。
  - 常駐部をロックする前に決めること：B5 EWP のタイムアウトで戻らない、B6 復旧の途中のリセットで REQ のループ防止が消える（GPBR0 の意味）、B7 WDT の巻き戻しと WDT_MR の間隔、B8 書き直しの回数の上限。
  - 実機が要る疑い：A-a FIFO の量の非同期読み（繰り上がりの途中）、A-c コマンドの取りこぼし、A-d HSMCI（CMD12 の間のエラー、SDSC）、A-e CDI の CDDA とデータの交互読みで FAT のたどり直し、C-A 256 セクタの PIO 書き込みの分割。
- 根拠：各担当の報告（ファイル:行、使い捨てテストはスクラッチパッド）。テスト：bootcore 133・fwupdater 13・fwimage 48（2 skip）・netgd-recv quick 41・netgd-send 43・discimg・fatmap・sdfast・gamecfg すべて通過。ファジングで GDI 30 万・CDI 20 万・LFN 30 万件、パニックなし。
  2E `resident,sd-fast` のスタック：使える 7,160 B、静的な最深 約 6.2 KB（`load_by_name` 3,360 B が最大）、割り込み用の残り約 1 KB。
- Opus の検証：A2（`ide.rs:2547`・`:2677`）、A4（`ide.rs:986`）、A5（`gdi.rs:890`）、B2（`update.rs` の `set_fws` は `ewp_page` の中だけ）、C1（`job.py:233-242`）、C3（`cdi.rs:81-86` と `image.py:227-235`）をコードで確認。その他は担当の報告のまま（未検証）。
- 信頼度：確認済み（ビルド・テスト・コード）と推測が混在、表ごとに区別。実機は未検証。
- 関連：`docs/research/fable-debug-2026-11-20.md`。修正はまだしていない。

### R90 R89 の指摘の修正（ユーザー「全部」。Fable×2・Sonnet×2 を worktree で並列、Opus が統合）
- 問い：R89（`fable-debug-2026-11-20.md`）の確認済みの指摘をすべて直す。担当ごとにファイルを分け、各自の worktree のブランチで作業→Opus が main にマージ（衝突なし）。
- **ファーム `ide.rs`（Fable、573e95e5）**：
  - A1 `wait_host` に自デバイスの新コマンドで抜ける `Stall::OwnCommand`。`aborted()`（リセット、または opcode ≠ 0 の pend）と `disarm()`（スロット 19 に 0）を足し、`stream_from_sd`・`stream_pio_from_sd`・`handle_disk_read`・`handle_disk_write`・`send_data_in` で状態・バイト数・IRR を書く前に確かめる。中断時は何も返さず次のコマンドへ。
  - A2 DMA の CD_READ の途中の SD 失敗はエラー。**SD の失敗は両方の CD_READ で Error 0x34（MEDIUM ERROR、sense key 3＋ABRT）に**（従来 0x04。ホストの停止による失敗は 0x04 のまま）。
  - A4 `ide_task` の開始時に `MEDIA_PRESENT = gdi_ref().is_some()`（起動時にイメージが無ければ NOT READY、ディスクへの書き込みは受け付ける）。A7 0x08・0xA0 は `Role::Packet` だけ。
  - A8 書き込み FIFO の量が足りなければ CMD25 に流さず失敗／長さ 0 のデータ段階は DRQ なしで完了1回／`size_disk_from_mbr` に BPB の確認／既定のマウントの失敗（SUB_MOUNT の NO_SELECTION、`52 82 00 00`）は ILLEGAL REQUEST（GDmenu・openMenu には新しい挙動）。
  - A-a FIFO の量を2回読み（書き込みは小さい方、`room()` は大きい方）。A-b リセット・新コマンドの後に状態・INTRQ を書かない。A-c `ide_task` は両デバイスに pend が無くなるまで見直す。**`ack_command` の取りこぼしは未修正**（スロット 0 が「1 を書く」レジスタで、FPGA の変更が要る）。
- **ファームのそれ以外・discimg・fatmap（Sonnet、805f8c6f）**：A3 `resolve_long` は項目の生の 11 バイトを返す（`short_from_raw`、embedded-sdmmc 0.9.0 の `ShortFileName { contents: [u8; 11] }` への `transmute_copy`、サイズと整列をコンパイル時に確認。**クレートの版を上げるときは要確認**）。非 ASCII の名前は長い名前の照合を先に。
  A5 セクタサイズは 2048/2336/2352 だけ（discimg とファーム）、0 除算なし。A6 `sd-bench`・`fpga-diag` がコンパイル可。A8 `MAX_GDI_BYTES` 4 KB → 12 KB（既存の 14 KB の `loader_scratch` から、RAM 増加なし）、溢れたら Parse／`lookup` の循環の上限／非 ASCII のフォルダ名の照合 `widened_eq`。
  C3 CDI の版：v3.5 は末尾から、v3（0x80000005）は先頭から、v2 などは BadCdi（根拠は Flycast `cdipsr.cpp`、二次資料、実物の v3 では未確認）。C6 GDI の数値の範囲検査と先頭の空行。C7 `fat_next` はクラスタ数で範囲検査、`cluster_lba` は `Option`、fatmap の `checked_cluster_lba` と `Walk::Broken`。
- **自己更新（Fable、4dc49750）**：B1 `fwimage build` は SP が対象の SRAM0 の終わりと一致しなければ `BadTarget`（`--any-sp`）、プレーン1の無い 4E は `NoBitstream`（`--code-only`）。B2 `sd_recover*` の最初に `set_fws(FWS_RUN)`、模型は FWS 未設定から。B3 プレーン1の最後の語も比較（`bitstream_is`）。B4 参照の修正。
  B5 EWP のタイムアウトは戻らない（RAM のルーチンが `RSTC_CR`）。B6 GPBR0 の第2の値 `0xBCADB8B1`（復旧中）、見つけたら復旧せず REQ＋`RESULT_INTERRUPTED`(10)。B7 引き渡しで WDT_CR の巻き戻しを最初に（ジャンプの 100 µs 以上前）。B8 書いた復旧の失敗は1回の起動で3回まで（`Fallback::GiveUp`）。
  B9 sizeprobe は FCR の前に毎回 FSR、`lock_bits` は FCMDE で None（sizeprobe 6,674 → 7,034 B、8 KB 以内）。B10 fwupdater の `resident`：ビット0を見ない、ページ 0〜31 の EWP なし、`RSTC_CR` でリセット（形式2は不変、2,188 → 2,196 B）。B11 FORMAT.md に 4E 形式2の2イメージの窓。B12 GLB の失敗は `LOCK_UNKNOWN`（GPBR1 ビット14）、アプリが有効なら今回の復旧は `LockUnknown`(6)。
  取り決めの変更は `resident-app-contract.md` §10 の表。**`IFACE_GEN`・`DESC_VERSION` は 1 のまま**（常駐部もロックされた基板もまだ無く、区別すべき旧世代 1 が存在しないため）。
- **G2 ツール（Sonnet、f51b58a9）**：C1 前回の `result.ngr` で `DONE ok` の put を `job.ngj` から外す（警告つき）。C2 古い `reload/force/fragok.req` を `prepare` で消す、`force.req` は止められなかった実行の後にアプリが消す。C3 `check_cdi` は v3・v3.5 だけ。C4 ドライブが違えば `JobError`（`--placement copy`）。C5 .gdi は `
` で分け UTF-8→ANSI→latin-1。
  C6 サイズの上限 0xFFFFFFFE と `ngfs.c` の 64 ビット計算。C8 空のファイルの直後での再開。C10 `f_expand` の失敗で領域を表に戻す。C11 GDEMU.CFG を最大 64 KiB まで全部読む。C12 名前のバッファ 256、入らなければ NG_E_IO。C13 ヒントなしの `f_expand` を呼ばず EFRAG。C-A 書き込みは1コマンド 128 セクタまで。
- 確認（Opus、4つを合わせた main）：host テストは discimg・fatmap・gamecfg・sdfast・psload・lzma・bootcore（143）・fwupdater（15、`resident` も 15）・fwimage（55、3 skip）・netgd-recv（47）・netgd-send（52）・netgd-expect（10、1 skip）・gdprobe すべて通過。
  ファームのビルドはすべて成功（text+data）：4E 162,548+144、4E `resident` 161,900+332、2E 122,244+156、v60 68,696+156、v60 `resident` 66,568+408、**2E `resident,sd-fast` 122,112+156 = 122,268（上限 122,368 まで残り 100 B）**。`cargo check` で `sd-fast,fpga-diag`・`sd-bench`・`sd-list` もエラー 0。
- 注意：2E `resident,sd-fast` の残りは 100 B。次に機能を足すときは `flash-budget-2e.md` の案 2（`opt-level="z"`）か `handle`・`handle_packet` の `#[inline(never)]` を先に。`ide.rs` の修正は関数のインライン化の偶然で増減が隠れている（実費 約 +400 B）。
- 信頼度：ビルドとホストテストは確認済み。実機は未検証。**実機で見ること**：転送中の新しいコマンドで止まる（A1）、CD_READ の失敗時の 0x34 への BIOS の反応、起動時にイメージが無いときの NOT READY、既定のマウントの失敗での GDmenu・openMenu の反応、副への 0x08 の ABRT。
- Opus の検証：各ブランチの差分の範囲とマージ結果、全テスト・全ビルドを確認。`short_from_raw` の前提（embedded-sdmmc 0.9.0 の構造体）を確認。個々のロジックは担当の報告のまま。
- 関連：`mcu/netgd/src/{ide,fat,gdi,sdcard,main,resident}.rs`、`common/{discimg,fatmap}`、`mcu/{bootcore,fwupdater}`、`tools/{fwimage,netgd-send,netgd-recv}`、`docs/design/resident-app-contract.md`、`tools/fwimage/FORMAT.md`。

### R91 Google Drive の成果物を R90 の版に更新（Opus）
- ユーザーの問い「成果物は Google Drive に up した？」→ R87 の版（35285878）のままだったので更新。Drive の `NetGD` フォルダで、旧版の `firmware/`・`dreamcast/`・`docs/`・`はじめに読む.txt` を新しいフォルダ `old-35285878/` に移し（削除はしていない）、同じ構成で新しい版を置いた。
  - `firmware/`：e9df6141 をこの PC で `DEFMT_LOG=off` のリリースビルド。`netgd-v55-4e`（bin 573,920 B）、`netgd-v55-2e`（bin 122,400 B）、`netgd-v60-2e-nobitstream`（bin 68,852 B）の `.bin` と `.elf`。resident 版は常駐部本体が未完成のため入れていない（R87 と同じ）。
  - `dreamcast/`：KOS の CI 実行 44751974784（e9df6141、成功）の成果物 `dreamcast-elfs`（`netgd-recv.elf`・`netgd-fwupd.elf`・`gdprobe.elf`）。
  - `docs/`：README.md・PLAN.md・LOG.md（R91 まで）・user-tasks.html・fable-debug-2026-11-20.md。最上位に新しい `はじめに読む.txt`（R90 で変わった挙動を追記）。
- 確認：Drive が返したファイルサイズがローカルと一致。2E の .bin は Drive の判定で種類が別の表示になる（R87 と同じ、内容はそのまま）。
- 以後：新しい版を置くときは同じやり方（旧版を `old-<コミット>/` に移す）。

### R92 Supra 2026.03（Windows 版）の静的解析（Opus、詳細は `docs/research/supra-static-analysis.md`）
- 問い：出所のはっきりしない Supra の実行ファイルを、動かさずにどこまで確かめられるか。ユーザーがダウンロードを許可（「ダウンロード許可します。解析して」）。VirusTotal へのハッシュの照会は返事が無かったので、していない。
- 結論：**静的に見る限り、マルウェアらしい兆候は無い。** ただし AGM 製の主な実行ファイル（`Supra.exe`・`af.exe`・`Downloader.exe`・`yosys.exe`）は署名が無く、取得したのは Internet Archive の写しで公式の配布物との一致は未確認。「バックドアが無い」とは言えない。
- 根拠：
  - zip は 171,183,087 B、SHA-256 `81819687…5e2c4`、MD5・SHA-1 は Internet Archive のメタデータと一致。危ないパスなし、CRC 正常。
  - インポート表：socket・NETAPI32 などは同梱の Tcl と同じ組み合わせ（`yosys.exe` も同じ）。`GetAdaptersInfo` はノードロック型ライセンスの MAC とみられる。`CheckRemoteDebuggerPresent` あり。注入の API（`WriteProcessMemory` など）は無し。
  - 文字列：埋め込みの通信先 URL・IP は無し（Qt・XML・論文・CRL だけ、ドメインの一覧は Qt の公開サフィックスの表）。パッカーの跡なし（エントロピー 6.0〜6.4）。`.bat` は PATH を通して呼ぶだけ。
  - ESET `ecls.exe /clean-mode=none`：ファイル 1,827・オブジェクト 72,736、検出 0（定義 20261120）。Defender はこの PC では停止中。
- 注意：`urjtag/inpout32.dll` は `CreateService` でカーネルドライバ（`inpoutx64.sys`）を入れる（悪用の知られた古いドライバ）。urjtag は使わない。`zadig` は USB ドライバを差し替える。正式版のライセンスを要求すると、PC の識別情報が AGM に渡るとみられる。
- **R69 の訂正**：Supra 2026.03 の Yosys 0.61 に **`synth_agm` は無い**（上流の `synth_*` だけ）。AGM 向けの写像は `etc/af_map.tcl`（`yosys -import`）と `etc/arch/alta-*.ar`。`etc/AG16KDDF256.pinmap` はある。
- 勧め：動かすならネットワークを切った VM か別の Windows で、`af.exe`・`yosys.exe` だけを使う。次は小さな設計を通して通信が出ないかを見てから、NetGD の AG16K 版でビットストリームの実サイズを測る（実行はユーザーの判断）。
- 信頼度：ハッシュ・署名・インポート・文字列・ESET の結果は確認済み。用途の解釈（Tcl・ライセンス・Qt）は推測。Opus 単独で、Fable の検証なし。ファイルはスクラッチパッドにあり、リポジトリには入れていない（再配布にあたりうるため）。

### R93 Supra 2026.03 のハッシュを VirusTotal に照会（Opus、R92 の続き）
- ユーザーの許可「VirusTotal に照会してよい」により、内蔵ブラウザで `virustotal.com/gui/file/<SHA-256>` を開いた。送ったのは SHA-256 だけで、ファイル本体は送っていない（アップロードはしていない）。
- 結果：
  - **未登録（Item not found）**：zip（`81819687…5e2c4`）、`af.exe`、`Supra.exe`、`Downloader.exe`、`yosys.exe`、`openocd.exe`、`agrv32flash.exe`。**AGM 製の主な実行ファイルは、誰も VirusTotal に出したことが無い**ので、VirusTotal からは判断材料が得られない。
  - 登録あり・検出 0：`python_dist/python.exe`（約 70 エンジン中 0、照会の仕組みが働いていることの確認）、`urjtag/inpout32.dll`（71 中 0、「File distributed by Tenasoft SRL」）、`urjtag/jtag.exe`（約 70 中 0、2年前の解析）。
- 結論：R92 の判断は変わらない（静的にはマルウェアの兆候なし、言い切れない）。AGM 製のファイルの評判は VirusTotal に無い。ファイルをアップロードすれば約 70 のエンジンで調べられるが、ファイルが公開され VirusTotal の提携先に共有される（AGM のソフトの再配布にもあたりうる）ので、しないままにした（ユーザーの判断事項）。
- 信頼度：照会結果は画面で確認済み（分母の数は画面の読み取り）。

---

### R94 Supra の AGM 製実行ファイルを VirusTotal にアップロードする試み（Opus、R93 の続き）

- 担当：Opus。ユーザーの許可：「すべて上げる」（`af.exe`・`Supra.exe`・`Downloader.exe`・`yosys.exe` の4つ）。
- 問い：AGM 製の4つを VirusTotal に上げて、約 70 エンジンの判定を得られるか。
- 結論：**アップロードはできなかった。何も送っていない**。
  - 組み込みブラウザにはファイルを上げる機能が無い。Claude in Chrome の `file_upload` は1回 10 MB までで、指定した `<input type=file>` の ref が要る。
  - 1回 10 MB を超えるので、zip にした（Compress-Archive）：`af` 5,295,481 B、`Supra` 9,493,900 B、`Downloader` 9,513,972 B。`yosys` は zip で 19,477,052 B、7z（`-mx=9`、BCJ2）でも 11,418,336 B で、10 MB に入らない。
  - VirusTotal のアップロード画面は shadow DOM の中にファイル欄があり、`find` と `read_page` からは見えない（隠しの textarea しか取れない）。`/old-browsers/` も同じ画面に戻される。3回試して止めた。
  - API（`/api/v3/files`）は API キーが要るので、Claude からは使わない（キーの入力は禁止事項）。
- 根拠：4ファイルの SHA-256 が R92 の値と一致（`sha256sum`）。ブラウザでの操作結果は上のとおり。
- 信頼度：確認済み（アップロードしていないこと）。
- 次の段階：ユーザーが自分で https://www.virustotal.com/gui/home/upload に `scratchpad/supra/x/bin/` の3つと `map/bin/yosys.exe` をそのまま上げる（Web 画面は 650 MB まで受け付ける）。結果は新しい項目として記録する。
- Opus による検証：該当なし（Opus 自身の作業）。
- 関連：`docs/research/supra-static-analysis.md`、R92、R93。

### R95 Supra 2026.03 の追加の検証：他の脅威情報、深い静的解析、出所（Opus・Fable、R94 の続き）

- 担当：
  - Opus：ハッシュ照会と出所の確認。
  - Fable：深い静的解析（サブエージェント）。Opus が要点を逆アセンブルで確認した。
- ユーザーの指示：「他の方法で検証して」。
- 問い：VirusTotal に上げられないなら、ほかの方法で安全性をどこまで確かめられるか。
- 結論：
  - **Kaspersky OpenTIP** に `af.exe`・`Supra.exe`・`yosys.exe` の記録があった。3つとも、2026-05 から約 10 回観測されていて、未分類で検出名は無い。MD5 も一致した。`Downloader.exe` と zip は登録が無い。
  - **`Supra.exe` のフックは WH_GETMESSAGE（3）で、Qt のもの**だった。キー入力を記録する種類ではない。
  - 情報を盗む・遠隔操作する・居座る・解析を妨げる仕組みは見つからなかった。ネットワークのコードは Tcl の `socket` の中だけ。埋め込みのファイルやオーバーレイも無い。
  - 4つは同じ環境で1時間以内に続けてビルドした形になっている。
  - 公式の配布物と同じかどうかは、まだ確かめられていない（Web に公式のハッシュが無い）。
- 根拠：
  - `docs/research/supra-static-analysis.md` §9。
  - OpenTIP の結果ページ：`opentip.kaspersky.com/<sha256>/results`。
  - `objdump -d --start-address=0x1408858b0` の出力：`mov $0x3,%ecx` → `call *0xbfd1e2(%rip) # 0x141482ac8`（SetWindowsHookExW の IAT）。
  - `md5sum` の結果。
- 信頼度：
  - 確認済み：ハッシュ照会、フックの種類、import の参照元。
  - 推測：TLS コールバックのうち1つが jemalloc のもの、`GetAdaptersInfo` の用途、`Supra.exe` の 16 KB の高エントロピー領域の中身。
- Opus による検証：あり（フックの呼び出し箇所を逆アセンブルし、MD5 を照合した）。
- 関連：R92、R93、R94、`docs/research/supra-static-analysis.md`。

### R96 Drive の成果物を c821d0c5 に更新（Opus）

- 担当：Opus。ユーザーの指示：「検証はこれで良しとします。GoogleDriveにupして」。
- 問い：e9df6141（R91）から変わった成果物を Drive に反映する。
- 結論：
  - e9df6141 から変わったのは `docs/research/LOG.md` と `docs/research/supra-static-analysis.md`（新規）だけで、ファームウェアなどは変わっていない（`git log e9df6141..HEAD --stat`）。
  - Drive の `docs/` に、新しい `LOG.md`（218,057 B、R95 まで）と `supra-static-analysis.md`（16,102 B）を上げた。
  - 古い `LOG.md` は新しく作ったフォルダ `old-e9df6141/` に移した。
  - Supra の実行ファイルや zip は上げていない（再配布にあたるため）。
- 根拠：Drive が返した大きさが手元の `wc -c` と一致した。フォルダは https://drive.google.com/drive/folders/1u4Rmb1VWBFqc2f2mUeHfYpwxwod3c65H 。
- 信頼度：確認済み。
- Opus による検証：該当なし（Opus 自身の作業）。
- 関連：R91、R95。

### R97 NetGD 専用メニュー `netgd-menu` の設計（Fable、Opus が一部を確認）

- 担当：Fable（設計）。ユーザーの指示：「すべてやる」「役割を与えて並列処理して」。
- 問い：GDmenu・openMenu の代わりになり、BBA 経由の書き込み（G2）をまとめた Dreamcast 側のメニューを、どう作るか。
- 結論：詳細は `docs/design/menu-app.md`（9e063d7b、main に取り込み 2596acef）。
  - フォルダ `01` に置く KOS アプリにする。メニュー自身が SD を読み取り専用で走査して一覧を作る。
  - 起動は、`52 82 lo hi` で番号を指定してマウントし、READY を待ってから BIOS に渡す（既定は `arch_menu()`）。
  - **ファームの変更は要らない**。
  - BBA があれば、取り込み画面で PC から SD に書ける。BBA が無くても、一覧と起動は動く。
  - 取り込みのプロトコルは新しい T2（単体の TCP）。Dreamcast が 64 KiB ずつ要求し、PC が答える。結果は既存の `NGD:` 行で返す。G2 設計 5.4 の表は、この設計の §8 で置き換える。
  - netgd-recv の中核（`recv_core.c`）は変えずに、相対参照で使う。追加するのは、読み取り専用のフラグ、FAT 全体を走査しない軽いマウント、`fwctl`。
  - 実装は 12 の手順。手順 1〜4 は KOS が要らない。手順 9〜12（UDP 探索・ファーム更新・箱絵・実機の数字で決めるもの）は任意。
- 根拠：
  - 設計書の §5.2（コマンドのバイト列）と §8（プロトコル）。
  - CI が `tools/*/Makefile` のうち `Makefile.rules` を含むものを全部ビルドすることは、Opus が `tools/ci/kos-build.sh` の 31〜40 行で確認した。
- 信頼度：
  - 設計：推測（実機は未確認）。
  - KOS の API 名（`arch_menu`・`net_init` など）：記憶に基づく推測で、KOS 2.3.0 のヘッダでは確かめていない（§10）。
  - 実機でしか分からないことは 11 件ある（§14）。重いのは次の3つ。
    1. `52 82` の後に BIOS のメニューに戻り、新しいディスクを起動できるか。
    2. `arch_reboot()` がハードリセットを出すか。出す場合、`reset_goto=1` だとメニューに戻ってしまう。
    3. イメージをマウントしたままセカンダリを読めるか。
- Opus による検証：一部（CI の範囲、ブランチの差分が設計書と索引の2ファイルだけであること）。
- 関連：R8（G2 設計）、R13・R14（`0x52`）、R48・R62（netgd-recv）、`docs/design/menu-app.md`。

### R98 2E のフラッシュ削減をオプトインで用意（Sonnet、Opus が差分を確認）

- 担当：Sonnet（実装）。
- 問い：2E の `resident,sd-fast` は余りが約 100 B しかない。既定の挙動を変えずに、削減案をすぐ使える形にできるか。
- 結論：
  - `mcu/netgd/Cargo.toml` にプロファイルを2つ足した（3c80ad3c・a4a20688）。ソースと feature は変えていない。
    - `release-z`：`opt-level="z"`。
    - `release-z-hot-s`：`release-z` のうち、`lzma`・`embassy-atsam3`・`psload` だけを `s` に戻す。
  - 使い方：`DEFMT_LOG=off cargo build --profile release-z --features sam3u2e,resident,sd-fast`。出力は `target/thumbv7m-none-eabi/release-z/netgd`。
  - 大きさ（text+data、`llvm-size`）：

    | ビルド | `release` | `release-z` | `release-z-hot-s` |
    |---|---:|---:|---:|
    | 2E `resident,sd-fast` | 122,268 | 114,588（−7,680） | 115,104（−7,164） |
    | 2E `sam3u2e` | 122,400 | 114,256 | 114,572 |
    | 4E 既定 | 163,112 | 147,468 | 147,756 |
    | board-v60 | 68,852 | 60,840 | 61,144 |

    2E の `resident,sd-fast` の余りは、約 7.3〜7.8 KB に増える。
  - 見送った案：
    - 案 3（`trim` の共用）：既定のビルドの生成コードが変わりうる。
    - 案 d（LZMA の辞書 8 KiB）：作業メモリが +4 KiB 増え、2E の SRAM0（16 KiB）を圧迫する。
    - 案 1（`list_root_dir`）：すでに feature `sd-list` の裏にあって、既定では入っていない。
  - `fwimage.py seal` は、両プロファイルの ELF で成功した。CI は `release` のパスを決め打ちしているので、CI では作らない。
- 根拠：
  - `docs/research/flash-budget-2e.md` §7。
  - 既定の5つの構成で、変更前後の bin と ELF の SHA-256 が一致した（同じ §7.4）。
  - `git diff main...` で、変更は `Cargo.toml` のプロファイル 24 行と文書だけ（Opus が確認）。
- 信頼度：大きさとバイト一致は確認済み。速度は未測定で、実機での比較が要る（IDE の応答、CD_READ の DMA、CDDA、FPGA の起動）。
- 注：4E の基準値（163,112）は R90 の値（162,692）と少し違う。測り方（`DEFMT_LOG` の有無など）の違いとみられる（推測）。2E と v60 は一致している。
- Opus による検証：差分の確認だけ。ビルドはし直していない。
- 関連：R81、R86、`docs/research/flash-budget-2e.md`。

### R99 Supra 2026.03 で AG16K 版をビルドし、ビットストリームの実サイズを測った（Fable、Opus が数字を確認）

- 担当：Fable（ツールの立ち上げ）。ユーザーの許可：「Supra を実行する許可します」。
- 問い：G1 で止まっていた「AG16K のビットストリームの実サイズ」（R66・R69・R81）はいくつか。埋め込めるか。
- 実行の環境：
  - Windows サンドボックスはこの PC に入っていない。有効にするとシステム設定の変更になるので、使わなかった。
  - 代わりに、Supra 2026.03 の **Linux 版**を Internet Archive から取得した。MD5 `6bf833a5…`・SHA-1 `edc93fee…` はアーカイブのメタデータと一致した。
  - WSL（Ubuntu 24.04）の中の、**ネットワークを切った名前空間（`unshare -rn`、`lo` だけで停止中）**で動かした。
  - 動かしたのは `af_cmd`・`af_setup`・`af_map`・`af_run` だけ。書き込み器・ドライバ・GUI・ライセンス関係は動かしていない。
  - 同梱のライセンスで、拒否されずに最後まで動いた（理由は調べていない）。ログに通信のエラーは無い。ただしシステムコールは追っていない（`strace` が無い）。
- 結論（詳細は `docs/research/ag16k-supra-build.md`）：
  - 資源：ロジック 2,291 / 16,624（13 %）、LUT 1,980、FF 1,089、M9K 14 / 56、PLL 1。
    **FIFO 5個はすべて M9K に載った**。R39・R32 の「非同期読み出しで LUT に膨らむ」懸念は、このフローでは起きない。
  - タイミング：48 MHz 系の Fmax は 90〜98 MHz、11.2896 MHz 系は 138〜175 MHz。
  - 非圧縮のビットストリームは 552,352 B（`_slave.rbf`）。
  - **`build.rs` と同じ LZMA の設定（`preset=9e,dict=4KiB,lc=0,lp=0,pb=0`）で 37,727 B**。
    - シードとクロックのピンを変えた3回で 37,727〜38,609 B。
    - R32 の見積もり（55〜75 KB）より約 17 KB 小さく、R81 のしきい値（約 53 KB）を約 15 KB 下回る。
    - `common/lzma` で展開すると、元と全バイト一致した。
  - AGM の圧縮（LZW、既定）は 255,887 B で、LZMA をかけても 71,381 B。**埋め込むなら「非圧縮を LZMA」一択**。
- 見つかった問題：
  1. 付属の `af_map.tcl` は inout を入力と出力に分け、`af` が別々のボールに置く。`.vqm` を後処理して `alta_io` にまとめる（`fixio.py`、32 組）のが必須。
  2. PLL は `alta_pllve`（`generate_pll` で生成）で通った。11.2896 MHz の入力に使えるピンは限られる（J4・T14 は通り、G16 は失敗）。
  3. `af_run` は、ピンが未割り当てのとき Error を出すのに、終了コード 0 で生成物を出す。
  4. 制約の約 9 % が効いていない。
- 根拠：
  - `ag16k-supra-build.md`。生成物とスクリプトは WSL の `~/supra-linux/work/`（リポジトリには入れていない）。
  - Opus が自分で `xz --format=raw --lzma1=preset=9e,dict=4KiB,lc=0,lp=0,pb=0 -c OpenGDEMU_slave.rbf | wc -c` を実行し、37727 を確認した。ファイルの大きさ 552,352 B も確認した。
- 信頼度：
  - 確認済み：大きさと LZMA の数字。
  - 推測：実機での動作（コンフィグ、PLL のロック、I/O、タイミング）は一切未確認。ピン配置は仮で、このビットストリームは基板に流せない。PLL の帰還の結線、`fixio.py` 後のネットリストは目視だけ。
- Opus による検証：あり（LZMA の大きさを独立に再計算した）。
- 関連：R32、R39、R66、R69、R81、R92、`docs/design/g1-ag16k-port.md`、`docs/research/ag16k-config.md`。

### R100 R89 A-c（ack でコマンドを取りこぼす）の修正と、slot 19・slot 5 の地雷の修正（Fable、Opus が確認）

- 担当：Fable（設計・デバッグ・実装）。コミットは b27f115c・971801bb。main への取り込みは cf3c3105。
- 問い：`ack_command` が `command_pend` を無条件に消すため、取り込みと ack の間に来たコマンドが消える（R89 A-c）。これを FPGA を変えて直せるか。
- 原因（窓は2つ）：
  1. ソフト：単純なハンドラは「Status を書く → ack」の順。ホストが BSY=0 を見て次のコマンドを書くと、直後の ack がそれを消す。
  2. ハード：ack のストローブが数クロック幅あり、同じクロックの Command の書き込みに勝つ。

  どちらの場合も、次のコマンドは BSY=1・pend=0・エッジなしで止まる。
- 修正（番号つき ack、`docs/design/mcu-fpga-handshake.md`）：
  - FPGA（`ide_device.py`）：
    - Command を書くたびに進む7ビットの `cmd_seq` を足した。スロット 0 を読むと、bit 14:8 が番号、bit 15 が 1。
    - 書き込みで bit 15=1 のときは、番号が一致し、かつ同じクロックに Command の書き込みが無いときだけ pend を消す。bit 15=0 は従来どおり。
  - ファーム（`ide.rs`）：
    - `take_command` は、スナップショットの前後でスロット 0 を読み、番号が一致するまで取り直す。
    - `ack_command` は、その番号を書き戻す。
  - 互換：古いビットストリームは上位バイトが 0 と読めるので、従来の ack になる。古いファームは bit 15=0 で書くので、従来の動作になる。新旧どの組み合わせでも動く。
  - slot 19：bit 12:8 を、ビットごとの書き込みマスクにした（0 なら従来どおり全部を書く）。中断の後の `disarm()` が、新しい PACKET の CDB の段階（PKT_PHASE）を消していた実害を直した。DMA モードとフロー制御は、あえてまとめて書くままにした（文書化）。
  - slot 5：MCU からの書き込みは下位バイトだけに届くようにした。
- 根拠：
  - 新しいシミュレーションのテスト6件（`test.py` :1033〜1262）。変更前の論理に当てると失敗し（`ack_keeps_command_written_after_snapshot` など）、変更後は通る。`& ~cmd_wr` を外すと失敗するので、ハードの窓も実際に試している。
  - **Opus が取り込み後の main で再実行した**：`test.py` 36、`test_cdda.py` 3、`test_timing.py` 5、`test_top.py` 5、`test_fifo.py` 10、すべて通過。`main.py`（両ターゲット）で作り直しても、`out/` に差分が出ない。
  - 2E `resident,sd-fast` は 122,112+156（変更前と同じ、Opus が確認）。
  - Fable の測定：4E は +20 B、2E と v60 は −460 B（インライン化の変化）。ホストテストは discimg 116・lzma 5・gamecfg 31 件で、失敗 0。
  - 2E `resident,sd-fast` の「残り約 100 B」は、512 B 単位に丸めた数字。512 B の境界まで実際に空いているのは 348 B（`.image_pad`）。
- 信頼度：シミュレーションとビルドは確認済み。実機は未確認。
- **注意**：同梱の `OpenGDEMU.rbf`（v5.5 用）は Quartus で作り直していない。作り直すまで、実機の FPGA は古い動作（従来の ack）のまま。
- まだ直していないこと：単純なハンドラは `complete()` を通らずに Status を書くので、BSY=1 の間に来たコマンドの BSY を、古い Status が消すことがある。コマンドそのものは失われず、次に処理される。
- 実機で見たいもの：BIOS の起動、DMA の CD_READ、WinCE のタイトル、DreamShell でのディスクの読み書き。新旧両方のビットストリームで確かめる。
- Opus による検証：あり（取り込み後のシミュレーション・ビルド・サイズ、`take_command`・`ack_command`・スロット 0 の論理を読んだ）。
- 関連：R89（A-c）、R90（573e95e5、レベルでの監視）、`docs/design/mcu-fpga-handshake.md`、`docs/AddressMapMCU.md`。

### R101 NetGD 専用メニュー `netgd-menu` の実装（設計の手順 1〜8）（Sonnet、Opus が確認）

- 担当：Sonnet（実装）。コミットは aecba5f5〜d618d5a1 の8つ。main への取り込みは c4cea201。
- 問い：R97 の設計の手順 1〜8 を実装し、ホストのテストと CI の KOS ビルドで確かめられるか。
- 結論：
  - `tools/netgd-menu/`（一覧・情報・起動・取り込み画面、NGTP サーバ、KOS 層）を作った。
  - `tools/netgd-recv` に足したもの：読み取り専用フラグ、軽いマウント、`fwctl` の6関数、模型の `0x52`・TEST UNIT READY。
  - `tools/netgd-send` に足したもの：`push`・`remote`（`ngtp.py`）。
  - mcu・fpga・`recv_core.c` は変えていない。
  - 設計からのずれ：
    - `nm_plat_controller()` を足した。
    - `NM_NET_AGAIN` を足した（届いていない状態と切断を分けるため）。
    - NGTP のエラー名（`EPROTO`・`EBADCRC`・`ESTATE`）を決めた。
    - 5分間通信が無いときに閉じる判定が、符号なしの引き算で誤って閉じていた不具合を直した。
  - **CI の KOS ビルド（KOS 2.3.0）**：
    - 全ファイルが、本物のヘッダで警告 0 でコンパイルできた。設計 §10 で未確認だった KOS の API 名（`arch_menu`・`net_init`・ソケットなど）は、少なくとも宣言の上では存在する。
    - リンクは失敗した。`Makefile` のオブジェクトの一覧に `ngtp_frame.o`・`ngtp_srv.o` が抜けていたため（44846460694 の ld の出力：`undefined reference to ngtp_srv_end` ほか）。Opus が一覧に足して直した。
- 根拠：Opus が取り込み後の main で再実行した。
  - `python tools/netgd-recv/test/run_tests.py`：52 件 OK（以前の 47 件 + 新しい 5 件）。軽いマウントの読み出しは 8 コマンド、FAT の全走査は 250 コマンド。
  - `python tools/netgd-menu/test/run_tests.py`：40 件 OK（U1〜U8・L1〜L14・N1〜N14。N7 は 12 か所で電源断を模擬）。
  - `tools/netgd-send` の `unittest`：67 件 OK。
  - CI の Build and Test（44846460649）は成功した。
- 信頼度：ホストのテストと KOS のコンパイルは確認済み。実機は未確認。
- 実機でしか分からないこと（設計 §14）：`52 82` の後に BIOS から起動できるか、`arch_reboot()` の動き、BBA なしで `net_init` が待たされないか、`make cdi` のツール名。
- Opus による検証：あり（テストの再実行、CI のログの確認、リンクの修正）。
- 関連：R97、`docs/design/menu-app.md`、`tools/netgd-menu/README_ja.md`。

### R102 Google Drive の成果物を 33545021 に更新（Opus）

- 担当：Opus。ユーザーの指示：成果物は Google Drive にも上げる（常設の指示）。
- 問い：R97〜R101 の成果（メニュー、番号つき ack、Supra でのビルド、release-z）を Drive に反映する。
- 結論：
  - R91 と同じやり方で、前の版（`firmware/`・`dreamcast/`・`docs/`・`はじめに読む.txt`）を `old-e9df6141/` に移した。削除はしていない。
  - 同じ構成で、新しい版（22 ファイル）を置いた。
    - `firmware/`：33545021 をこの PC で `DEFMT_LOG=off` のリリースビルドにしたもの。
      - `netgd-v55-4e`（bin 573,920 B）
      - `netgd-v55-2e`（bin 121,952 B）
      - `netgd-v60-2e-nobitstream`（bin 68,392 B）

      それぞれ `.bin` と `.elf`。
    - `dreamcast/`：KOS の CI の実行 44846846136（33545021、成功）の成果物 `dreamcast-elfs`。中身は `netgd-menu.elf`（新）・`netgd-recv.elf`・`netgd-fwupd.elf`・`gdprobe.elf`。
    - `docs/`：README・PLAN・LOG（R101 まで）・user-tasks.html・menu-app.md・netgd-menu の README_ja・mcu-fpga-handshake.md・ag16k-supra-build.md・flash-budget-2e.md・fable-debug・supra-static-analysis.md。
    - 最上位に、新しい `はじめに読む.txt`（R92〜R101 の変更点と、実機で最初に見てほしいこと）。
  - Supra のファイルと、仮のピン配置の AG16K ビットストリームは上げていない（再配布にあたる／基板に流せない）。
- 根拠：Drive が返した大きさが、手元のファイルと全部一致した。
- 信頼度：確認済み。
- Opus による検証：該当なし（Opus 自身の作業）。
- 関連：R91、R96。

### R103 v5.5 の FPGA ビットストリームを CI の Quartus で作り直した（Sonnet がワークフロー、Opus が実行・確認）

- 担当：
  - Sonnet：ワークフロー `.github/workflows/fpga.yaml` を書いた（a1a945ca）。
  - Opus：イメージを取れなかったときに切り替える処理を足し、CI で実行して rbf を取り込んだ。
- 問い：R100 の番号つき ack を実機で効かせるには、v5.5 の `OpenGDEMU.rbf` を作り直す必要がある。この PC には Quartus が無い。CI で作れるか。
- 結論：**作れた**。新しい rbf をリポジトリに入れた。
  - このフォークの GHCR には Quartus のイメージが無い（`quartus_container.yaml` をこのフォークで実行したことが無い）。
    上流の `ghcr.io/cepawiel/opengdemu/quartus2:latest` は、誰でも取得できる公開イメージだった（匿名のトークンで manifest が 200）。
    そこで、このフォークのイメージが無いときは上流のものを使うようにした。
  - 実行 44852741531（Quartus II 13.0 SP1、上流のイメージ digest `sha256:d468cf04…`）の結果：
    - Full Compilation は成功。エラー 0、警告 259。
    - 最悪の setup slack は +3.865 ns、hold は +0.215 ns。
  - 新しい rbf は 73,713 B（SHA-256 `6618252f…`）。前の rbf は 73,821 B（`04d9c2f7…`）。
    `build.rs` と同じ設定の LZMA では 48,772 B で、前の 49,629 B より 857 B 小さい。
  - ファームの大きさ（text+data、新しい rbf を入れたもの）：

    | ビルド | 大きさ |
    |---|---|
    | 4E | 161,708+144 |
    | 4E resident | 161,412+300 |
    | 2E | 120,924+156 |
    | 2E `resident,sd-fast` | 121,088+156 |

    2E の `resident,sd-fast` は約 1.1 KB 空いた。
- 根拠：CI のログ（上の slack の値と「Quartus II Full Compilation was successful」）、`sha256sum`、`xz … | wc -c`、`llvm-size`。
- 信頼度：ビルドは確認済み。**実機は未確認**。古い rbf は git の履歴に残っているので、実機で問題が出たら戻せる。
- Opus による検証：あり（ログ・ハッシュ・大きさ）。
- 関連：R100、`.github/workflows/fpga.yaml`、`.github/workflows/quartus_container.yaml`。

### R104 netgd-menu の実装のレビュー（Fable、読むだけ）

- 担当：Fable（独立したレビュー。リポジトリは変更していない）。
- 問い：実機に持ち込む前に、R101 の実装（`tools/netgd-menu`、netgd-recv への追加、netgd-send の `push`）に正しさのバグは無いか。
- 結論：実機の前に直すべきものが2つ、検討が要るものが1つ。書き込みの安全性（マウント中の書き込み、MBR、電源断）に新しい欠陥は無い。
  1. **（高）BBA があっても「BBA not found」になる**（`net_kos.c:27-34`、`main_kos.c:9`）。
     - KOS は `INIT_NET` が無いと、起動時に `bba_init()`・`la_init()` を呼ばない。ドライバが登録されないので、`net_init(0)` は -1 を返す。
     - 修正：`net_init` の前に `bba_init()`（必要なら `la_init()`）を呼ぶ。
     - 関連（低）：DHCP が失敗した後の再試行が無い。`net_dhcp_request` が最大 60 秒止まる間に、画面の表示が無い。
     - 信頼度：一次資料（上流の KallistiOS v2.1.0・v2.2.1・master のソース）。ユーザーのフォークそのものは読んでいない。
  2. **（高）`--slot auto`（既定）で同じコマンドをもう一度実行しても、再開にならない**（`push.py:99-109, 156-162`）。
     - 中断した途中のフォルダも「使用中」と数えられ、次の空き番号に全部を送り直す。途中のフォルダは残る。
     - 信頼度：確認済み（スクラッチの試験で、1回目は 03、2回目は 04 になり、`/03` に `DISC.NGP`・`NETGD.CKP` が残った）。
     - 修正：auto のとき、途中の状態の番号フォルダに先に `PUT resume` を試す。
  3. **（中、推測）メニューの TUR のポーリングが UNIT ATTENTION を消費する**（`nm_launch.c:52-63`、`ide.rs:1532-1548`）。
     - ファームは UA を BIOS に残す設計なので、BIOS が古い TOC のままになるおそれがある。
     - `52 82` が成功で返った時点で READY なので、TUR の待ちは要らないとみられる。
     - 修正案：BIOS に渡すときに TUR を送らないビルドオプションを用意し、実機（H2）で両方を試す。
- 問題なしと確認したもの：
  - NGTP のフレーム・CRC・長さ・状態が、C と Python で一致している。
  - ファームの `0x52` の応答とメニューの扱いが一致している。
  - `net_init` を無プロトタイプで呼んでも、SH4 の ABI では安全。
  - G1 のデバイスの選択、バッファの境界、書き込みの安全性。
- あとでよいもの：
  - A：黙って切れた接続が残り、新しい接続に応答しない（`ngtp_srv.c:317-327`）。
  - B：同じフレームで2つのボタンを同時に押したときの遷移（`nm_ui.c:593-601`）。
  - C：セッションの終了に失敗したときの扱いが、経路によって違う（`nm_ui.c:527-537`）。
  - D：「Stop safely」の後に、画面まで閉じてしまう。
  - E：EWOULDBLOCK のたびに `thd_sleep(1)` していて、速度の上限が約 800 KB/s とみられる（H6）。
  - F：番号が重複したとき、メニューの表示とファームがマウントするゲームが食い違いうる（H8）。
- 根拠：上記の `ファイル:行`。ホストの試験は全部通過（メニュー 40・recv 52・send 67）。再現スクリプトはスクラッチの `menureview/t_auto_resume.py`（リポジトリには入れていない）。
- Opus による検証：まだ（修正の段階で確かめる）。
- 関連：R97、R101、`docs/design/menu-app.md` §14。

### R105 古い Status が次のコマンドの BSY を消す競合を、番号つき Status で修正（Fable、Opus が確認）

- 担当：Fable（デバッグ・修正）。コミットは 5bc053c3（FPGA）・0cf783ad（ファーム）。main への取り込みは R105 のコミット。
- 問い：R100 で残した問題。単純なハンドラが書く古い Status が、その間に来た次のコマンドの BSY（PACKET なら CDB の DRQ）を消して、ホストが前のコマンドの結果を読んでしまう。これを直せるか。
- 原因（窓は2つ）：
  1. ソフト：Status を決めてから書くまでの間。
  2. ハード：MCU の書き込みのストローブが、同じクロックの Command の書き込みの `bsy.eq(1)` に勝つ。

  ハードの窓は、ファームだけでは閉じられない。
- 修正：
  - FPGA（スロット 1）：書き込みで bit 15=1 のときは、bit 14:9 が `cmd_seq` の下位6ビットと一致し、かつ同じクロックに Command の書き込みが無いときだけ、Status と INTRQ を反映する。
  - ファーム：`set_status`・`set_status_intrq` を `post_status` に通し、`ACK_TOKEN` から番号を付ける（`ide.rs:330-333`、Opus がビットの対応を確認：`(t << 1) & 0x7E00` で seq の下位6ビットを bit 14:9 に置く）。
  - 例外：`complete()` の「COMMAND_PEND が立っているのに Command が 0x00」の経路は、従来の形式のまま。
  - 互換：新旧のファームとビットストリーム（R100 より前を含む）の、どの組み合わせでも従来どおりかそれ以上に動く。
  - 番号は6ビットなので、間に Command がちょうど 64 回か 128 回書かれたときだけ、古い Status が通る。
- 根拠：
  - 新しいテスト3件（`stale_status_keeps_bsy_of_next_command`・`status_strobe_does_not_clear_bsy_of_command_write`・`status_write_forms`）は、変更前は失敗し、変更後は通る。
  - **Opus が取り込み後の main で再実行した**：`test.py` 39・`test_cdda` 3・`test_timing` 5・`test_top` 5・`test_fifo` 10 件、すべて通過。Verilog を作り直しても差分なし。
  - 2E `resident,sd-fast` は 121,608+156（R103 の新しい rbf を入れた状態）。
- 直していないこと：Error（スロット 3）・割り込み理由（スロット 5）・バイト数には番号を付けていない（新しいコマンドのハンドラが書き直す）。「Command=0x00 の latch」の原因は調べていない。
- 信頼度：シミュレーションとビルドは確認済み。実機は未確認。rbf は CI で作り直す（R107 の予定）。
- Opus による検証：あり（シミュレーションの再実行、`post_status` の読み、2E の大きさ）。
- 関連：R100、R103、`docs/design/mcu-fpga-handshake.md` §2.1。

### R106 Supra の AG16K ビルド手順をリポジトリに入れ、PS で流す時間を見積もった（Fable、Opus が中身を確認）

- 担当：Fable（ツールの統合・見積もり）。コミットは 293465c5・c5ec2cd1。main への取り込みは R106 のコミット。
- 問い：R99 の手順を誰でも再現できる形でリポジトリに入れられるか（Supra のファイルは入れない）。6.0 のファームにビットストリームを埋め込めるか。PS で流すのに何秒かかるか。
- 結論：
  - `fpga/agm/` を追加した：`build.sh`・`fixio.py`・`mkasf.py`・`mkpll.py`・`pll.tcl`・`src/OpenGDEMU.v`・`src/OpenGDEMU.sdc`・`pins/PROVISIONAL.asf`・`README_ja.md`。
    - `build.sh` は `SUPRA_HOME` が必須で、Supra を `unshare -rn` の中でしか動かさない。`unshare -rn` が使えなければ止まる（build.sh:59）。
    - PLL は、ビルドのたびに Supra の `generate_pll` で作る。その出力（`Audio_PLL.v`）はコミットしない（Supra の出力そのものなので）。
    - 仮のピンで作った出力は、必ず `OpenGDEMU_ag16k-provisional.rbf` という名前になり、ファームは拾わない。印の無いピンファイルは、66 ポートを1回ずつ割り当てていないと拒否する。
    - `fpga/agm/output/` は gitignore した。**Supra のツリーのファイルも、ビットストリームも、リポジトリに入っていない**（Opus が `git ls-tree` で確認）。
  - 再現（WSL、`unshare -rn`）：今のコアで `.rbf` 552,352 B、LZMA 39,857 B。LUT 2,027・FF 1,103・M9K 14。48 MHz 系の Fmax は 88.3 MHz。
    - **同じ入力でも、Supra の `.rbf` は毎回ビット単位では一致しない**（`af_run` の中で変わる）。LZMA 後の大きさは 36,684〜39,952 B の幅がある。見積もりには 40〜42 KB を使う。
    - `--seed 1` では配線が終わらなかったので、`--timeout`（既定 1,200 秒）を足した。
  - 埋め込み（39,857 B の rbf を一時的に置いて測った）：

    | ビルド | text+data | 122,368 B までの余り |
    |---|---:|---:|
    | `board-v60` | 112,236 | 10,132 |
    | `board-v60,resident,sd-fast` | 112,548 | 9,820 |
    | 同（`release-z`） | 104,872 | 17,496 |

    **R66 の「埋め込み」は、大きさの面で余裕をもって成り立つ**。測った後に rbf は消した。
  - PS で流す時間（見積もり）：
    - GPIO のビットバンで、1ビットあたり約 16 サイクル（96 MHz で DCLK は約 6 MHz）。
    - **AG16K は約 1.2〜1.7 秒、v5.5 は約 0.45〜0.7 秒**（+0.75〜1.0 秒）。
    - Dreamcast がどれだけ待てるかは不明（リポジトリにある根拠は「約 6 秒遅れると CDB-DRQ のエラー」だけ）。
    - PS の時間は、埋め込みでも SD でも同じなので、R66 の決め手にはならない。短くする案を5つ、`ag16k-supra-build.md` §13-4 に書いた（未実装）。
- 気づいた点（直していない）：`mcu/netgd/build.rs` の「`.bin` を置いた」という警告は先頭の `ff 55` を見ているが、Supra 2026.03 の `.bin` は `96 7e 3c 5a` で始まるので出ない。
- 根拠：`docs/research/ag16k-supra-build.md` §11〜§14、`fpga/agm/README_ja.md`。
- 信頼度：
  - 確認済み：手順の再現と大きさ。
  - 推測：PS の時間（公称のサイクル数で、フラッシュの待ちの効き方は未確認）。実機は一切未確認。
- Opus による検証：一部（リポジトリに入ったファイルの一覧、`pll.tcl` と `build.sh` の `unshare` の強制）。WSL での再ビルドはしていない。
- 関連：R66、R81、R99、`fpga/agm/`。

### R107 R105 の Verilog から作った rbf は、2E の `resident,sd-fast` に入らない（Opus）

- 担当：Opus。
- 問い：R105（番号つき Status）の FPGA の変更を、v5.5 の rbf に入れられるか。
- 結論：**CI でビルドはできたが、まだ入れていない**。2E の `resident,sd-fast` が 788 B 溢れるため。
  - 実行 44854550992（9c05b7d0）：Full Compilation は成功。setup slack は +3.792 ns、hold は +0.215 ns。
  - rbf は 74,685 B（SHA-256 `aaec5987…`）。LZMA で 51,372 B。R103 の rbf（73,713 B、LZMA 48,772 B）より 2,600 B 大きい。
    Quartus の圧縮済みの rbf は、配置によって大きさが変わり、圧縮済みのデータには LZMA があまり効かない。
  - 新しい rbf を入れた大きさ：
    - 2E `sam3u2e`：123,000+156（`resident` なしのフラッシュ 131,072 B には入る）。
    - 2E `resident,sd-fast`：上限 122,368 B を超えて、リンクに失敗する。`lazy-extents` を外しても失敗する。
    - `--profile release-z`（R98）なら 116,488+160 で入る。
  - CI（`build.yaml:72`）は `--release --features sam3u2e,resident,sd-fast` を作るので、この rbf を入れると CI が落ちる。
    そこで、リポジトリの rbf は R103 のもの（`6618252f…`）のままにした。
  - R103 の rbf と新しいファームの組み合わせでも動く。Status の番号は無視されて従来どおりになり、番号つきの ack（R100）は効く。
- 選択肢：
  1. 2E `resident,sd-fast` だけ `release-z` で作る（resident は配布していない開発用の構成）。
  2. Quartus のシードや設定を変えて、小さい rbf が出るまで試す。
  3. Quartus の圧縮を切り、LZMA に任せる（`build.rs` の注によると約 5 KB 小さくなるが、PS で流すビット数が倍になる）。
  4. R103 の rbf のままにする（今の状態）。
- 根拠：CI のログ、`xz … | wc -c`、`cargo build` のリンクのエラー、`llvm-size`。
- 信頼度：確認済み。
- Opus による検証：該当なし（Opus 自身の作業）。
- 関連：R98、R103、R105、`mcu/netgd/build.rs` の冒頭の注。

### R108 netgd-menu の任意の手順 9（UDP 探索）と 11（箱絵）を実装（Sonnet、Opus が確認）

- 担当：Sonnet（実装）。コミットは 80b0c081・1e4d5cd4。main への取り込みは 4b6b64f6。
- 結論：
  - 手順 9（`nm_disc.c`）：取り込み画面を開いている間、UDP 20039 で `NGTP-DISCOVER 1` に `NGTP-HERE 1 name=… app=… state=idle|busy` で答える。合言葉とポートは答えに入れない。
    PC 側は `netgd-send discover` を足した。`push`・`remote` で `--host` を省くと探索し、1台だけ見つかればそれを使う。
  - 手順 11（`nm_art.c`）：`NETGD.ART` は、16 B のヘッダ（`NGAR`、128×128）と RGB565 LE で、計 32,784 B。
    カーソルが 300 ms 止まったら、軽いマウントのまま 1 フレームに 4 KiB ずつ読む。読めなければ絵が出ないだけ。
    PC 側は `netgd_send/art.py`（Pillow は任意で、無くても内蔵の PNG 読み取りで作れる）と、`push --art`。
  - 決めたことは `tools/netgd-menu/README_ja.md` の「実装メモ」にある。
- 根拠：
  - Opus が取り込み後の main で再実行した：メニュー 58 件（2回とも OK）、recv 52、send 98。
    Sonnet は、メニューの全件で一度だけ 2 件が失敗したと報告している（再実行では通る。原因は不明で、負荷によるタイミングのずれとみられる）。
  - CI の KOS ビルド（44855310846）は成功した。UDP の `socket`/`bind`/`recvfrom`/`sendto` も、KOS 2.3.0 のヘッダでコンパイルできた。
- 信頼度：ホストのテストと KOS のコンパイルは確認済み。実機は未確認（H5 読み取りの時間、H10 右端に絵が収まるか）。
- Opus による検証：あり（テストの再実行、CI）。
- 関連：R97、R101、R104。

### R109 R104 の指摘の修正（Sonnet、Opus が確認）

- 担当：Sonnet（実装）。コミットは 74fc7ba8・4d3e59ec・c5d76002・eb0899d8。main への取り込みは 75da760f。
- 結論：
  1. BBA：`net_init` の前に `bba_init()` を呼ぶ。`la_init()` は、ヘッダがあるときだけ呼ぶ。
     2回目の Y で IP が 0 なら、DHCP をやり直す。DHCP の前に「Starting network ...」を表示する。
  2. `--slot auto`：`LIST /` で途中の状態（NETGD.CKP か `*.NGP`）の番号フォルダに、先に `PUT resume` を試す。EEXIST なら次へ進む。
     中断したら、`--slot NN` 付きの再実行のコマンドを表示する。レビューの再現は試験にした（2回目も同じ 03 で終わり、途中のファイルは残らない）。
  3. TUR：`NM_HANDOFF_TUR`（既定 0）を足した。既定では `52 82` が成功したら TUR を送らずに BIOS に渡し、UNIT ATTENTION を BIOS に残す。
     1 にすると従来どおり。実機の H2 で両方を試す（README_ja.md）。
  4. あとでよいもの：
     - A：黙って切れた接続を、新しい接続で置き換える。
     - B：1フレームに1つの遷移だけ。
     - C：セッションの終了に失敗しても、閉じていれば一覧に戻る。
     - D：ESTOP の後の B は、離すまで無視する。

     E（速度）と F（番号の重複）は README に書いただけ。
- 根拠：
  - Opus が取り込み後の main で再実行した：メニュー 76、recv 52、send 108（2回とも OK）。
  - CI の KOS ビルド（44857651127）は成功した。`bba_init`・`la_init`・`net_dhcp_request` も、KOS 2.3.0 のヘッダでコンパイルできた。
  - Sonnet は、netgd-send で一度だけ原因不明のエラーが1件出て、再実行では通ったと報告している。R108 のメニューの件と合わせて、ホストの試験に時々失敗するものがある（未調査）。
- 信頼度：ホストのテストと KOS のコンパイルは確認済み。実機は未確認。
- Opus による検証：あり（テストの再実行、CI）。
- 関連：R101、R104、R108。

### R110 Google Drive の成果物を 07458751 に更新（Opus）

- 担当：Opus。常設の指示（成果物は Google Drive にも上げる）による。
- 結論：
  - 前の版（33545021）を `old-33545021/` に移した。
  - 新しい版を同じ構成で置いた（23 ファイル）。
    - `firmware/`：07458751 をこの PC でビルドしたもの。v5.5 の rbf は R103 のもの。
      - `netgd-v55-4e`（bin 573,060 B）
      - `netgd-v55-2e`（bin 120,580 B）
      - `netgd-v60-2e-nobitstream`（bin 67,868 B）
    - `dreamcast/`：KOS の CI の実行 44857651127 の `dreamcast-elfs`。`netgd-menu.elf` は 2,916,608 B。
    - `docs/`：前回の分に、`netgd-send-README_ja.md` と `fpga-agm-README_ja.md` を足した。
    - 最上位に、新しい `はじめに読む.txt`（R103〜R109 の変更点）。
- 根拠：Drive が返した大きさが、手元のファイルと一致した。
- 信頼度：確認済み。
- 関連：R102。

### R111 R105 の rbf を入れ、2E の `resident,sd-fast` は `release-z` で作ることにした（Opus、ユーザーの判断）

- ユーザーの判断：「release-z で入れる」（R107 の選択肢 1）。
- 結論：
  - v5.5 の `OpenGDEMU.rbf` を、R105 の Verilog から CI（44854550992）で作ったものに差し替えた。
    - 74,685 B、SHA-256 `aaec5987…`。LZMA で 51,372 B。
    - 番号つきの ack（R100）と番号つきの Status（R105）が、両方とも FPGA で有効になる。
  - CI（`build.yaml`）の変更：
    - 2E `resident,sd-fast` の確認を `--profile release-z` にした。
    - 配布している 2E（`--release --features sam3u2e`）のビルドを足した。
  - 大きさ（text+data、`DEFMT_LOG=off`）：

    | ビルド | 大きさ |
    |---|---|
    | 4E | 122,988+156 |
    | 4E resident | 121,800+472 |
    | 2E | 123,000+156（フラッシュ 131,072 B に入る） |
    | 2E `resident,sd-fast`（release-z） | 116,488+160 |
    | v60 resident | 65,652+312 |
- 根拠：手元で、CI の5つの構成をすべてビルドした。`sha256sum`。
- 信頼度：ビルドは確認済み。実機は未確認。`release-z` の速度も未確認（R98）。
- 注意：配布している 2E のイメージは `release` のままで、残りは約 8 KB。Quartus の rbf は配置によって大きさが ±1 KB ほど変わる（R107）。
- 関連：R98、R103、R105、R107。

### R112 Google Drive のファームウェアを ee99eea2 に更新（Opus）

- 担当：Opus。常設の指示（成果物は Google Drive にも上げる）による。
- 結論：
  - R111 で v5.5 の rbf が変わったので、Drive の `firmware/` を作り直した。前の `firmware/` と `はじめに読む.txt` は `old-07458751/` に移した。
  - 新しい `firmware/`（ee99eea2、`DEFMT_LOG=off` のリリースビルド）：
    - `netgd-v55-4e`（bin 575,660 B）
    - `netgd-v55-2e`（bin 123,180 B）
    - `netgd-v60-2e-nobitstream`（bin 67,868 B、前と同じ内容）
  - `はじめに読む.txt` を R111 の内容に直した。
  - `dreamcast/` と `docs/` は R110 のまま（変わっていない）。
- 根拠：Drive が返した大きさが、手元のファイルと一致した。
- 信頼度：確認済み。
- 関連：R110、R111。

### R113 Drive の docs の LOG と PLAN を差し替え（R112 の訂正）と、実機をつなぐ PC への移行の確認（Opus）

- 担当：Opus。問いはユーザーの「すべて GitHub と Google Drive に上げたか」「実機をつなぐ PC で開発できるか」。
- 結論：
  - GitHub：`main` と `origin/main` はどちらも 8e75bf2f で、差はない（`git fetch` のあとの `git log origin/main..main` は空）。
  - Drive：R112 では「`docs/` は変わっていない」と書いたが、これは誤り。07458751 のあと、`docs/research/LOG.md` と `docs/PLAN.md` は変わっていた（R111・R112）。
    - この2つを差し替えた。古いものは `old-07458751/` に移した。
    - 新しい LOG は 262,287 B、PLAN は 31,520 B。Drive が返した大きさは、手元のファイルと一致した。
    - ほかの docs は 07458751 のあと変わっていない（`git log 07458751..HEAD -- docs` で確かめた）。
  - 実機をつなぐ PC への移行：
    - リポジトリに入っているもの：CLAUDE.md、LOG、PLAN、CI、ビルドの手順。`git clone` すれば同じルールで続けられる。
    - リポジトリに入っていないもの：
      - Claude の会話の記録と記憶。記憶はこの PC の `~/.claude/projects/…/memory`、3件。
      - Supra 2026.03 の tar。再配布しないためコミットしていない。SHA-256 は e37eb1d2…8197。
      - WSL の環境と KOS のツールチェイン。KOS は CI でビルドしているので、手元に無くてもよい。
    - 書き込みは `.cargo/config.toml` の runner（`probe-rs run --chip ATSAM3U4E --protocol swd`）で行う。2E と 6.0 では chip を変える必要がある。
- 根拠：上のコマンドの出力と、Drive の `create_file` の応答。
- 信頼度：確認済み。移行の部分は、手順を確かめた段階で、まだ試していない。
- 関連：R110、R112。

### R114 新しい PC で Claude を始める手順を Drive に置いた（Opus）

- 担当：Opus。ユーザーの指示（「新しい PC で Claude をどう始めるか、方法を書いたテキストを Drive に上げて」）による。
- 結論：Drive の NetGD フォルダの直下に、`新しいPCでClaudeを始める方法.txt`（3,436 B）を置いた。中身は次の5つ。
  1. アプリとアカウントの準備、`gh repo clone`。
  2. 最初に送る文。
  3. 記憶のフォルダのコピー（任意）。
  4. 自分で用意するもの（Pico と probe-rs、Supra の tar と SHA-256、BBA、KOS は CI でよいこと）。
  5. 会話は移らないことなどの注意。
- 根拠：Drive が返した大きさ（3,436 B）が、手元のファイルと一致した。
- 信頼度：確認済み（上げたこと）。手順そのものは、まだ試していない。
- 関連：R113。

### R115 新しい PC への移行と、6.0 の 7 ピンヘッダの導通確認（1 回目）（Opus）

- 担当：Opus。問いはユーザーの「新しい PC に引き継ぎたい（置き場所は E から H）」と「導通確認をしたい」。
- 結論（移行）：
  - リポジトリを `H:\OpenGDEmu` に置いた（`git clone`、be2c8370 = R114）。リポジトリ内の `E:\` はコメントや README の例だけで、書き換えは要らない。
  - この PC に入れたもの：rustup と stable 1.100（`thumbv7m-none-eabi`）、probe-rs-tools 0.32.0（crates.io からビルド）、`fpga/amaranth/amaranth_env`（amaranth 0.5.8、amaranth-yosys 0.50.0.0.post123、Python 3.12）。`gh` はログイン済み。
  - 確かめたこと：`mcu/netgd` の `cargo build --release` が通る。`test.py` 39 件、`tools/netgd-send` の unittest 108 件がパス。WSL にディストリビューションは無い（AG16K の作業のときに入れる）。
- 結論（導通、基板は無電源、SD カードなし）：
  - 6.0 の部品面のヘッダは 7 ピン（SD スロットの横の縦列。`docs/boards/gdemu60/README.md` の「8 ピン」は誤りで、7 ピンが正しい）、3 ピン（U1 の横）、5 ピン（基板の端、U2 側）、2 ピン（ロゴの横、何かがはんだ付けされている）。
  - 7 ピン（ユーザーの数え方。どちらの端を 1 にしたかは未記録）：7 = GND（SD スロットの外枠と導通）、5 = R1、4 = R2、3 = R3、2 = R4、1 と 6 = GND とも R1〜R4 とも導通なし。
  - これは v5.5 の H1（`docs/PCB.md:28-38`：1 = 3.3V、2 = TDI、3 = TDO、4 = TMS/SWDIO、5 = TCK/SWCLK、6 = NRST、7 = GND）と同じ形。7 ピンは U1 の 1 番ピン（SWD の 7・9・11 番がある辺）の角のすぐそばにある。
  - **仮説**：4 = SWDIO（R2 経由）、5 = SWCLK（R1 経由）、6 = NRST、1 = 3.3V、2 = TDI、3 = TDO。
- 未確認：MCU の 7 番・9 番が R2・R1 の先につながること（最後の決め手）。1 番が 3.3V であること。3 ピン・5 ピンの中身。
- 根拠：ユーザーのテスターでの測定（会話）。部品面・裏面の写真（会話、24 枚）。
- 信頼度：導通の結果は確認済み（ユーザーの測定）。SWDIO・SWCLK の割り当ては推測（v5.5 との形の一致による）。
- Opus による検証：写真と `docs/PCB.md` との照合のみ。
- 関連：`docs/boards/gdemu60/README.md`、`docs/research/web-prep-user-tasks.md`（タスク 2）、R24、R32、R44。

### R116 6.0 の SWD ピンを確定（R115 の仮説の確認）（Opus）

- 担当：Opus。問いは R115 の仮説（7 ピンの 4 = SWDIO、5 = SWCLK）が正しいか。
- 結論：**確定**。ユーザーが無電源の基板で、U1 の 7 番ピン（TMS/SWDIO）と R2 の穴と反対側のパッド、U1 の 9 番ピン（TCK/SWCLK）と R1 の穴と反対側のパッドの導通を確かめ、どちらも導通した。
  - 7 ピン：4 = SWDIO（R2 経由）、5 = SWCLK（R1 経由）、7 = GND。Pico の SWD はこの 3 本でつなぐ。
  - 1 = 3.3V、2 = TDI、3 = TDO、6 = NRST は v5.5 からの推定のまま（未確認）。SWD の読み出しでは 3.3V と NRST はつながない。
- 根拠：ユーザーのテスターでの測定（会話）。U1 の 1 番ピンの位置は、基板の白い丸印・チップのくぼみ・刻印の向きの 3 点で判断（写真）。
- 信頼度：確認済み（ユーザーの測定）。
- 関連：R115、`docs/boards/gdemu60/README.md`、`docs/PCB.md:28-38`。

### R117 純正 GDEMU 6.0 に gdprobe を初めて実行（switch=off、dcload-ip の CDI）（Opus）

- 担当：Opus。問いは P5.5 の 1 回目：純正ファームの GDEMU 6.0 に、読み取り系のコマンドだけを送ると何が返るか。
- 環境：Dreamcast + BBA（HIT-0400）+ PC の本体の LAN 端子（192.168.10.1。USB の LAN アダプタは外していた）。GDmenu から DCLOAD-IP を起動。
  gdprobe はこの PC の DreamSDK（KOS 2.3.0、gcc 13.2.0）でビルド。設定は `label=stock`、`switch=off`、`cdread_flags=0x20`。
- 結論：
  1. **1 回目は打ち切り**（`docs/research/probe-records/stock_20261121_01_abort.txt`）：最初の TUR から `rc=timeout`、STATUS と IRQ_REASON がどちらも `0xae`。
     原因は **G1 バスの保護が閉じたまま**だったこと。gdprobe は `KOS_INIT_FLAGS(INIT_DEFAULT & ~INIT_CDROM)` で起動するので、KOS の `cdrom_init` が行う
     「0x005F74E4 にサイズを書き、BIOS をバス越しに読む」手順が走らない。dcload-ip から起動した KOS プログラムでは、保護の状態（0x005F74EC）が 0 だった。
  2. **修正**：`tools/gdprobe/gdraw.c` に `gdraw_bus_prepare` を追加し、`main.c` がプローブの前に呼ぶ。状態が 3（通過）でなければ `cdrom_init` と同じ手順を行う。
     バスのコントローラだけの操作で、ドライブのレジスタには書かない。前後の値を記録のヘッダに残す。
  3. **2 回目は最後まで成功**（`stock_20261121_02.txt`、`abort=0`）：`g1bus prot_before=0 prot_after=3 bios_read=2097152 us=551392`。
- 純正の応答（今マウントされている dcload-ip の CDI に対して。`img=0`）：
  - **ディスクの形**：GET_TOC はトラック 2 本（1 = CTRL/ADR 0x01・FAD 150、2 = データ 0x41・FAD 11852、lead-out 0x05017C）。**REQ_SES_0 = `02 00 02 05 01 7c`（セッション数 2）**、
    REQ_SES_1 = FAD 150、REQ_SES_2 = FAD 11852（`002e4c`）、REQ_SES_3 = CHECK。トラック 2 本の CDI でセッション 2 を返す（D-1 で直した NetGD の動作の正解データ）。
  - **D-3**：REQ_STAT = `02 2f 01 01 01 00 00 96 00 00`。**バイト 1 の上位 4 ビットが 2**（ディスクの形式。CD-ROM XA）、下位が 0xF。NetGD はここに形式を入れていない（D-3 の指摘どおり）。
  - **D-2**：GET_SCD 形式 1 = `00 15 00 0e 01 01 01 00 00 00 00 00 00 96`。末尾の位置は **バイナリの FAD（0x000096 = 150）**。NetGD は BCD/MSF で返している（D-2 の指摘どおり、純正は仕様と同じ）。
  - **CD_READ のバイト 1**：`0x20` と `0x28`（Mode 2 Form 1）が 2048 バイト、`0x10` が 2352 バイト、**`0x24`（Mode 1）は CHECK・センス 5/64/00**。純正はセクタの種別を検査する。
    `0x20` と `0x28` の CRC は同じ（cdc10aa3）。
  - **識別**：REQ_MODE（0, 32）= `...SE      Rev 6.42990316`（実機の GD-ROM と同じ文字列）。GDEMU のバージョン（`52 00`）= `00 00 05 02 00 05 20 05`。
  - **速さ**：CD_READ 16 セクタずつ（PIO）64 回で **2,279 KiB/s**（1 回 13.9〜16.5 ms）。1 セクタのシーク読み 1.3〜2.9 ms。TUR・情報コマンドは 17〜33 µs。
- 未確認：GD-ROM の GDI（03）、CDI 2・3 本（04・05）、音声入り GDI（06）、空フォルダ（07）への切替。これは `tools/mksdcard` で試験用の SD を作ってから（`switch=on`）。
  `compare.py --manifest` による照合も、その SD を作ってから。
- 根拠：`docs/research/probe-records/stock_20261121_01_abort.txt`・`stock_20261121_02.txt`、`H:\DC\tools\dc-bba-tools\logs\auto_20261121_221553.txt`・`auto_20261121_221752.txt`、
  KOS の `kernel/arch/dreamcast/hardware/cdrom.c`（`cdrom_init`）と `include/dc/g1ata.h:121-143`。
- 信頼度：記録の値は確認済み（実機）。`0xae` が「保護が閉じているときの値」という解釈は、修正後に正常な応答に変わったことからの推論。
- Opus による検証：記録を読み、D-1〜D-3 の記述（`docs/PLAN.md`）と照合。
- 関連：`tools/gdprobe/README_ja.md`（「ホストテストでできていないこと」の 2・7）、`docs/research/stock-gdemu-flow.md`、R31、R55、R71。

### R118 純正 GDEMU 6.0 の記録（R117）と NetGD の予測を比較し、明確な差を純正に合わせた（Opus）

- 担当：Opus（サイドセッション、worktree `H:\OpenGDEmu-compare`、ブランチ `compare/stock-vs-netgd`、コミット `86a75a3c`）。メインの Opus がホストテストを再実行して確認し、ユーザーの指示で main に fast-forward で取り込んだ。
- 問い：R117 の純正の記録（dcload-ip の CDI、img=0）と、NetGD が同じディスクに返すはずの記録の違いはどこか。どれを純正に合わせるか。
- 入力：`docs/research/probe-records/stock_20261121_02.txt`。CDI は `H:\DC\gdemu_sd_cdpark\44\disc.cdi`（md5 `00175584cb3d54dbdc18375d131200ea`）。
  予測は `cargo run --release --example expect -- --image <cdi> --img 0 --no-ua --cdread-flags 0x20 --header --end`、比較は `compare.py --only-common`。
- 結論：差分 13 件（HASH 1047 行はすべて一致）。
  - 純正に合わせたもの：
    1. REQ_STAT バイト 1 の上位 4 ビット = SECNR と同じディスク形式（D-3。CDI の 0x2 は純正と一致、GDI の 0x8 は記録待ち）。
    2. GET_SCD 形式 1 の位置をバイナリ FAD に（D-2。相対位置は記録では 0 のため、仕様に合わせた。推測を含む）。
    3. GET_SCD 形式 0 のビット展開を Q = 0x40、P と R〜W = 0 に（D-5。Q のビット列は元から一致）。
    4. REQ_SES_0〜2 のバイト 0 = ドライブ状態（待機中 0x02）（D-5。旧 g1bios_replay の 0x01 は一時停止中と解釈。推測）。
    5. CDI の GET_TOC は area 1 でも同じ TOC を返す（R11 の判断を変更）。
    6. REQ_MODE は純正の 32 バイト（`…SE      Rev 6.42990316`）の範囲内の任意の窓を返す。範囲外と長さ 0 は従来どおり ABRT。
    7. REQ_ERROR = 先頭 F0 + 保留中のセンスキー。キーはコマンドごとに 0 に戻し、UA では 6 を明示する。
  - NetGD のまま：GDEMU_VERSION（NetGD 自身の互換版と機能ビットを返す方針）、CD_READ `0x10` の 2352 バイト（生セクタ読みは機能追加）、
    CD_READ `0x24` の拒否（データ 1 点で規則が分からず、拒否すると今動くものを壊す方向）。
  - データ待ち：CHECK のときのレジスタ値（純正は status = 0x11、err = センスキー << 4。全エラー経路に及ぶので別作業）、REQ_STAT バイト 1 の下位（純正は待機中 0xF）。
  - 比較の差分は 13 件 → 5 件。
- テストとビルド：`common/discimg` の `cargo test` 全通過（メインでも再実行して確認）、`tools/netgd-expect/test_expect.py` OK（10 件、1 件スキップ）。
  text は 4E 164,696 → 164,740（+44）、2E 123,000 → 123,136（+136）、2E `release-z` の `resident,sd-fast` 116,488 → 116,504（+16。イメージ 116,664 B、上限 122,368 B まで残り 5,704 B）。サイズはサイドセッションの報告の値。
- 根拠：`compare.py --only-common` の出力（前 13 件・後 5 件）、`common/discimg/tests/atapi.rs` の `the_stock_record_of_the_dcload_cdi`（記録のバイトをそのまま照合）。
- 信頼度：純正の値は確認済み（実機の記録）。NetGD 側はホストテストとビルドだけで、実機では未確認。
- Opus による検証：サイドセッションが記録と予測を 1 行ずつ照合。メインがコミットの差分の範囲とホストテストを確認。
- 未確認（GD-ROM の記録待ち）：D-4（GDI のセッション数）、GDI の REQ_STAT 0x8・lead-out・TOC area 1、Mode 1 トラックでの CD_READ の種別検査、REQ_ERROR の ASC。
- 関連：R11、R55、R71、R117、`docs/PLAN.md`、`common/discimg/src/atapi.rs`、`mcu/netgd/src/ide.rs`、`common/discimg/examples/expect.rs`。

### R119 純正 GDEMU 6.0 でイメージを切り替えて調べた（mksdcard の試験用 SD、03〜07）（Opus）

- 担当：Opus。問いは P5.5 の 2・3 回目：純正は `52 82 n` の切替にどう応え、GD-ROM の GDI・CDI・空フォルダに何を返すか。
- 環境：R117 と同じ（Dreamcast + BBA + PC の本体の LAN 端子）。SD は別のカード（119 GB、MBR・FAT32）に `tools/mksdcard` の出力を書いたもの
  （`H:\NetGD_probe_sd`。01 = GDmenu v0.6、02 = dcload-ip（`H:\DC\gdemu_sd_cdpark\44\disc.cdi`）、03〜06 = 合成イメージ、07 = 空、ルートに GDEMU.ini）。
  書き込み後に全ファイルの大きさを照合（一致）。`verify.py` でも 03〜06 がマニフェストと一致。
- 記録：`docs/research/probe-records/stock_20261121_03_img3.txt`（`images=3`）、`stock_20261121_04_img3-7.txt`（`images=3,4,5,6,7`）。どちらも `abort=0`、`return_to=2` で 02 に戻った。
  `compare.py --manifest` で **HASH 1,050 件・1,056 件すべて一致**（純正の読み出しにデータ化けなし）。
- 結論：
  - **切替の手順**（03・04・05・02 で同じ）：`52 82 n` は即座に完了（status 0x50）。そのあと TUR が **2/3A/00（ディスクなし）→ 約 150 ms で 2/04/01（準備中）→ 約 300 ms で 6/28/00（ディスクが替わった）→ 約 335〜350 ms で READY**。
  - **D-4（GD-ROM のセッション数）**：03 の REQ_SES_0 = `01 00 01 00 fe 7e`（**セッション 1**、lead-out FAD 65150）、REQ_SES_1 = FAD 150、REQ_SES_2・3 は CHECK。
    NetGD の今の動作（1）と同じで、Flycast（2）とは違う。**D-4 は NetGD のままでよい**。
  - **GD-ROM の REQ_STAT**：`01 8f 41 03 01 00 b0 5e 00 00`。バイト 1 の上位 = **8**（R118 で仕様から入れた値が正しかった）、CTRL/ADR 0x41・トラック 3・インデックス 1・FAD 45150。
    バイト 0 のドライブ状態は 1（一時停止）。R117 の 2 回目は 2（待機）で、状態によって変わる。
  - **GD-ROM の TOC**：area 0 = トラック 1（0x41、FAD 150）と 2（0x01、FAD 906）、area 1 = トラック 3（0x41、FAD 45150）だけ（area 0 の分は FF）。
  - **CD_READ の種別検査**：GD-ROM（Mode 1）では `0x24` が通り `0x28` が 5/64/00。CDI（Mode 2 Form 1）では逆。`0x20` はどちらも通り、`0x10` はどちらも 2352 バイト。
    **純正は期待セクタ種別を検査する**（規則が 2 つのイメージで確かめられた）。
  - **CDI（04 = 2 トラック、05 = 3 トラック）**：どちらもセッション 2 個。05 の TOC はトラック 2（音声）を **FAD 602**（mkdcdisc の記述部の `start_lba` 452 + 150。pregap の頭）として返す。
    NetGD のパーサと同じ扱い（`tools/mksdcard/README_ja.md` の「限界」）。CDI では area 0 と area 1 に同じ TOC（R118 の変更と一致）。
  - **06（低密度領域に音声 3 本の GDI）は純正がマウントしない**：2/3A/00 → 2/04/01 → **2/3A/00 のまま**で 15 秒のタイムアウト。そのあと情報コマンドはすべて CHECK（センスキー 2）。
    03（音声 1 本）は通るので、**低密度領域のトラックが 3 本以上の GDI を純正は受け付けない**可能性が高い（原因は未確定。GDI の書式はどちらも同じ形）。NetGD は受け付ける。
  - **07（空フォルダ）**：06 と同じく 2/3A/00 のままでタイムアウト（ディスクなしの扱い）。そのあと 02 への切替は普通に成功し、純正は固まらない（R18 の欠陥 1 の参考）。
  - **速さ**：03 の CD_READ 16 セクタずつで 2,278〜2,285 KiB/s（R117 の CDI と同じ）。**GET_SCD 形式 1 だけ約 24 ms かかる**（ほかの情報コマンドは 17〜34 µs）。
- 設定の不備：`cdread_flags` を既定（0x24）にしたので、04・05（Mode 2）では IP_READ とスループット試験が CHECK で飛んだ（`TP_SUMMARY ok=0`）。データの照合は CDREAD_FLAGS の行で済んでいる。
  CDI の速さを測るなら `cdread_flags=0x20` で再実行する。
- 未確認：06 を拒む理由（トラック数か、低密度領域の配置か）。CHECK のときの G1 バスのレジスタ値の扱い（R118 の「データ待ち」のまま）。
- 根拠：上の 2 つの記録、`compare.py --manifest H:\NetGD_probe_sd\NETGD-PROBE-MANIFEST.json <記録>` の出力（`hashes: 1050 match` / `1056 match, 0 mismatch`）、`H:\NetGD_probe_sd\06\disc.gdi`・`03\disc.gdi`。
- 信頼度：記録の値は確認済み（実機）。06 の理由と、ドライブ状態 1/2 の意味は推測。
- Opus による検証：記録を読み、R117・R118 と PLAN の D-1〜D-5 と照合。
- 関連：R18、R71、R117、R118、`tools/mksdcard/README_ja.md`、`docs/research/stock-gdemu-flow.md`。

### R120 純正 GDEMU 6.0 の CDI の読み出し速度を測り直した（R119 の設定の不備の補い）（Opus）

- 担当：Opus。問いは、R119 で測れなかった CDI（04・05）の CD_READ の速さ。
- 設定：`images=4,5`、`return_to=2`、**`cdread_flags=0x20`**（R119 は 0x24 のままで、Mode 2 の CDI では純正に CHECK で断られていた）。SD は R119 と同じ。
- 記録：`docs/research/probe-records/stock_20261121_05_cdi-tp.txt`（`abort=0`）。`compare.py --manifest` で **HASH 2,098 件一致、不一致 0**、2 件は照合できず（下の postgap）。
- 結論：
  - **速さは GD-ROM と同じ**：CD_READ 16 セクタずつ 64 回で 04 = 2,273 KiB/s、05 = 2,281 KiB/s（1 回 13.9〜16.5 ms、中央値 13.98 ms）。
    R117（dcload-ip の CDI）・R119（GD-ROM の GDI、2,278〜2,285 KiB/s）と変わらないので、**純正の速さはイメージの種類によらず、1 回 32 KB の PIO で約 14 ms** と見てよい。
  - 1 セクタのシーク読みは 1.3〜3.1 ms。切替は 04・05・02 とも約 0.35 秒で READY（R119 と同じ）。
  - **postgap のセクタは 2,324 バイトで返る**：シーク試験の最後の点（04 = FAD 15853、05 = FAD 16405。lead-out の直前、mkdcdisc が置く 2 セクタの postgap）を
    `0x20` で読むと、純正は **2,324 バイト（Mode 2 Form 2 のユーザーデータの大きさ）**を返した。マニフェストに無い領域なので照合はできない。
    NetGD がこのセクタに何バイト返すかは未確認（次に比較するときの項目）。
- 信頼度：確認済み（実機の記録）。「速さはイメージによらない」は 4 種類のイメージ（dcload-ip の CDI、03、04、05）での観察。
- Opus による検証：記録を読み、R117・R119 の値と比較。
- 関連：R117、R118、R119、`tools/mksdcard/README_ja.md`（postgap の注意）。

### R121 純正が 06 の GDI を拒む理由の切り分け（08・09 を追加）（Opus）

- 担当：Opus。問いは R119 の「06（低密度領域に音声 3 本、高密度領域のデータがトラック 5）を純正がマウントしない」理由。
- 仮説：A = 低密度領域のトラックが 3 本以上（高密度領域がトラック 3 から始まらない）だと拒む。B = トラックの総数が 4 本以上だと拒む。
- 方法：`tools/mksdcard` に `--set variants` を追加し、2 つの GDI を `H:\NetGD_probe_sd_v2` に作った（`verify.py` でマニフェストと一致、`tests/test_mksdcard.py` 17 件パス）。
  - `08`：低密度領域 = データ（LBA 0）+ 音声（756）、高密度領域 = データ（45000、IP.BIN）・音声（55150）・データ（55900）。全 5 トラック。
  - `09`：低密度領域 = データ（0）+ 音声（756）+ 音声（1506）、高密度領域 = データ（45000、IP.BIN）。全 4 トラック。
  ユーザーが試験用 SD に `08`・`09` をコピーした（SD 上の大きさの照合はしていない）。gdprobe は `images=3,6,8,9`、`return_to=2`。
- 記録：`docs/research/probe-records/stock_20261121_06_gdi-variants.txt`（`abort=0`）。`compare.py --manifest` を 2 つのマニフェストで実行し、
  03 と 08 の HASH はそれぞれのマニフェストと**すべて一致**（1,050 件ずつ、不一致 0）。
- 結論：
  - **03 は受け付け**（基準。R119 と同じ値）、**06 は今回も拒否**（2/3A/00 → 2/04/01 → 2/3A/00 で 15 秒のタイムアウト。再現する）。
  - **08 は受け付け**：切替は約 0.35 秒で READY。TOC の area 1 = トラック 3（0x41、FAD 45150）・4（0x01、FAD 55300）・5（0x41、FAD 56050）。
    REQ_SES_0 = `01 00 01 01 02 02`（セッション 1、lead-out FAD 66050）。**トラックの総数が 5 本でも問題ない**（仮説 B は否定）。
  - **09 は拒否**：06 と同じ並び（2/3A/00 → 2/04/01 → 2/3A/00）で 15 秒のタイムアウト。
  - したがって **純正は、低密度領域のトラックが 2 本（トラック 1 = データ、トラック 2 = 音声）で、高密度領域がトラック 3 から始まる GDI だけを受け付ける**（仮説 A）。
    実際の GD-ROM の構成どおりで、それ以外の GDI はディスクなしとして扱う。
- NetGD への影響：NetGD は 06・09 も受け付ける（パーサは構成を問わない）。市販の GD-ROM から作った GDI はこの形を外れないので、互換性の問題にはならない。
  純正に合わせて拒むかどうかは、今は決めない（拒む利点が無い）。
- 注意：09 は SD 上のファイルを照合しておらず、読み出しも無いので、コピーの失敗で拒まれた可能性は残る。06（PC でコピーし、大きさを照合済み）が同じ結果なので、可能性は低い。
- 根拠：上の記録、`H:\NetGD_probe_sd_v2\08\disc.gdi`・`09\disc.gdi`、`compare.py --manifest` の出力。
- 信頼度：08 の受け付け・06 の拒否は確認済み。09 の拒否は確認済み（ただし上の注意）。「規則」は 4 つの GDI（03・06・08・09）からの推論。
- Opus による検証：記録を読み、R119 と照合。
- 関連：R119、`tools/mksdcard/mksdcard.py`（`gdi_spec_08`・`gdi_spec_09`・`make_variants`）、`tools/mksdcard/README_ja.md`。

### R122 R121 の 09 の再確認（SD 上のファイルを照合してから）（Opus）

- 担当：Opus。問いは R121 の注意点：09 が拒まれたのは、SD へのコピーの失敗のせいではないか。
- 方法：試験用 SD を PC に挿し、`H:\NetGD_probe_sd_v2` の `08`・`09` を上書きでコピーし直し、全 11 ファイルの MD5 を元と照合（すべて一致）。
  そのあと gdprobe を `images=9`、`return_to=2` で実行。
- 記録：`docs/research/probe-records/stock_20261121_07_img9-recheck.txt`（`abort=0`）。
- 結論：**09 は今回も拒否**。2/3A/00 → 約 150 ms で 2/04/01 → 約 300 ms で 2/3A/00 に戻り、15 秒のタイムアウト（R121 と同じ）。02 への切替は約 0.34 秒で READY。
  中身が正しい 09 でも拒まれるので、**R121 の規則（低密度領域はトラック 1・2 だけ、高密度領域はトラック 3 から）は確定**とする。
- 根拠：上の記録、MD5 の照合（11 ファイル、不一致 0）。
- 信頼度：確認済み。
- 関連：R121。

### R123 R119〜R122 の純正の記録と NetGD の予測の比較（GD-ROM・CDI・空フォルダ・切替）（Opus）

- 担当：Opus（サブエージェントが比較、メインが確認）。問いは R118 で比べなかった記録（03〜09 と切替）で、純正と NetGD の差はどこか。
- 方法：main（43c5f4b4）の `common/discimg/examples/expect` と `tools/netgd-expect/expect_sd.py` で同じイメージの予測を作り、
  `compare.py --only-common` で `stock_20261121_04_img3-7.txt`・`05_cdi-tp.txt`・`06_gdi-variants.txt` と比較。切替（`SW_*`）は `ide.rs` を読んで手で比較。
  生の差分は 246・26・88 行。同じ原因から出る行をまとめると 15 件。
- 差（D1〜D15）：
  - D1 **GD-ROM の lead-out**：純正は最後のトラックの本当の終わり（03 = FAD 65150、08 = FAD 66050）。NetGD は市販ディスクの大きさ（FAD 549300、`GDROM_LEADOUT_LBA`）まで埋める。
    読めない範囲を「ある」と答えることになる（シーク試験の差はすべてこれが原因）。**新規**。
  - D2 REQ_STAT・REQ_SES のバイト 0：純正は切替のあと 01（一時停止）、NetGD は 02（待機）。R117 では純正も 02 で、状態による。
  - D3 REQ_STAT バイト 1 の下位（繰り返し回数）：純正 F、NetGD 0。
  - D4 GD-ROM の待機中のヘッド位置：純正はトラック 3・FAD 45150、NetGD はトラック 1・FAD 150（CDI はどちらもトラック 1・FAD 150）。
  - D5 CHECK のレジスタ：純正は status 0x11・err = センスキー << 4。NetGD は 0x51、範囲外で err 0x04（ABRT）など（R118 の「データ待ち」）。
  - D6 範囲外のセッション：純正は CHECK・センスキー 5、NetGD は ABRT でキーは 0。
  - D7 **REQ_ERROR の ASC/ASCQ**：純正は 3A/00・04/01・28/00・64/00 を入れる。NetGD は常に 0。
  - D8・D9 CD_READ の種別検査（R118 で保留のまま）、D10 `0x10` の生セクタ（同）。
  - D11 **06・09 の GDI**：純正はマウントしない（R121）、NetGD はマウントし、低密度領域の音声トラックを area 1 の TOC に入れる。**新規**、方針の問題。
  - D12 **空フォルダ（07）**：純正は切替を受け付けて「ディスクなし」になる（あとの切替で戻る）。NetGD は `52 82 07` を断り（0x51/0x54、センスキー 5）、前のディスクがマウントされたまま。
  - D13 **切替のあとの NOT READY**：純正は 2/3A/00 → 約 150 ms 2/04/01 → 約 300 ms 6/28/00 → 約 340 ms READY。NetGD は即座に UNIT ATTENTION 1 回のあと READY
    （`ide.rs` の `APPLY_SWAP_WINDOW = false`。この仕組みは「純正のデータ待ち」で止めてあり、オンにする条件がコメントに列挙されている）。
  - D14 CDI の postgap のセクタ：純正 2,324 バイト、NetGD 2,048 バイト。
  - D15 GDEMU_VERSION（R118 で NetGD のままと決定）。
- 一致したもの：REQ_MODE の 3 つの窓、何も無いときの REQ_ERROR、GD-ROM の GET_TOC area 0（03・08）、area 1 のトラック（lead-out 以外）、CDI の TOC（両方の領域）、
  GD-ROM のセッション数 1・CDI の 2、REQ_STAT のディスク形式、CDI の GET_SCD、IP_READ、各フラグでの CRC、HASH と TP のデータ（postgap の 2 件以外）。
- 判断：D1・D3・D7 は純正に合わせる（R125 で実装。R124 で見つかった IDENTIFY の差 D16 も同時に）。D5・D13 はエラーを返すすべての経路に関わるので別作業。D12 は方針をユーザーと決める。D2・D4・D6・D14 は影響が小さいので保留。
- 根拠：サブエージェントの比較の出力（scratchpad の `compare2\cmp_*.txt`）、`common/discimg/src/atapi.rs:23-86`、`mcu/netgd/src/ide.rs:1340-1366`。
- 信頼度：純正の値は確認済み（実機）。NetGD 側はホストでの予測（`expect`）とソースの読み取りで、実機では未確認。
- 関連：R18、R117〜R122、R118。

### R124 純正 GDEMU 6.0 の IDENTIFY PACKET と、時間の値のぶれ（Opus）

- 担当：Opus。問いは (1) 純正は ATA の IDENTIFY PACKET DEVICE（0xA1）に何を返すか、(2) R119〜R122 の時間の値は実行ごとにどれだけぶれるか。
- 方法：gdprobe を `identify=on`、`images=3`、`return_to=2` で実行（R119 の 1 回目と同じ条件 + IDENTIFY）。
- 記録：`docs/research/probe-records/stock_20261122_08_identify.txt`（`abort=0`、HASH 1,050 件一致）。
- 結論：
  - **IDENTIFY PACKET は 80 バイト**（status 0x50）：バイト 0〜2 が 0x20、3〜15 が 0、16〜31 = `SE`、32〜47 = `CD-ROM DRIVE`、48〜63 = `6.42`（それぞれ空白で 16 バイトに埋める）、64〜79 が 0。
    本物の GD-ROM ドライブの形式（ATA 標準の 512 バイトではない）。**NetGD は標準の 512 バイト（機種 `OpenGDEMU GD-ROM`、版 `1.00`）を返していて違う（D16、新規）**。
  - **時間のぶれ**（03 を 4 回：R119 の 2 回、R121、今回）：切替から READY まで 331〜341 ms、CD_READ 16 セクタの中央値 13.999〜14.010 ms（スループット 2,278〜2,285 KiB/s）、
    シーク読みの中央値 1.73〜1.77 ms・最大 3.16〜3.26 ms、GET_SCD 形式 1 は 24.4〜24.9 ms。**どれも 1〜3 % 以内で、基準値として使える**。
- 根拠：上の記録と R119・R121 の記録（`stock_20261121_03_img3.txt`・`04_img3-7.txt`・`06_gdi-variants.txt`）の img=3 の行。
- 信頼度：確認済み（実機）。
- 関連：R119、R121、R123、`mcu/netgd/src/ide.rs` の `stage_identify_packet`。

### R125 純正の応答 4 件を NetGD に採用（D1 lead-out・D3 繰り返し回数・D7 ASC/ASCQ・D16 IDENTIFY）（Opus）

- 担当：Opus（サブエージェントが実装、メインがテストの再実行と差分の範囲を確認）。worktree `H:\OpenGDEmu-stock2`、ブランチ `stock/leadout-asc-repeat`、コミット `383a2ccb`（main 43c5f4b4 から）。
- 問い：R123・R124 の差のうち、純正の動きがはっきりしていて影響が小さい 4 件を純正に合わせる。
- 結論：
  - **D1**：GDI の lead-out を「最後のトラックの開始 + セクタ数」にした（セクタ数はトラックファイルの大きさ ÷ セクタ長。`gdi.rs` の `parse_image` と `expect.rs` の既存の処理）。
    TOC area 1 の FAD 549300 への水増しをやめ、REQ_SES(0) も同じ規則。`GDROM_LEADOUT_LBA` はトラック表が空のときの予備値だけに残す。lead-out の CTRL は最後のトラックのもの（03 で 0x41、純正と一致）。CDI は変更なし。
    シーク・読み出しの範囲チェックはトラックごとのセクタ数を使っていて、この定数は使っていなかった。
  - **D3**：CD-DA を再生していないとき REQ_STAT バイト 1 の下位を 0xF に。再生中は繰り返し回数のまま（純正の再生中の記録は無い）。
  - **D7**：REQ_ERROR のバイト 8・9 に ASC/ASCQ。`DeviceState::pending_asc` と `medium_changed()`（マウント後の UA = 6/28/00）・`not_ready()`（メディア無し 2/3A/00、準備中 2/04/01）・`clear_sense()`。
    MEDIUM ERROR（キー 3）と ILLEGAL REQUEST（キー 5）の ASC は純正の値が分からないので 0 のまま。起動時の UA も 28/00 にした（純正の電源投入時の値は不明）。
  - **D16**：IDENTIFY PACKET を純正の 80 バイト（`IDENTIFY_PACKET_REPLY`、バイト数 80）に。転送後 `finish_pio_in` で DRQ を落とす（無いと gdprobe が 80 バイトを超えて読み続ける）。セカンダリの IDENTIFY DEVICE（0xEC）は変更なし。
- テスト：PLAN の決まりどおり期待値を先に純正の値に。GDI 03・08 の TOC の末尾と REQ_SES_0、メディア無しの REQ_ERROR（`f0 00 02 00 00 00 00 00 3a 00`）、REQ_STAT の `8f`、IDENTIFY の 80 バイトを固定。
  `common/discimg` の `cargo test` 全通過（メインでも再実行）、`test_expect.py` OK（10 件、1 件スキップ）。
- 比較（`stock_20261121_04_img3-7.txt`、`--only-common`）：246 → 230 行。D1（GET_TOC_1、REQ_SES_0、SEEK_01〜15）と D3 の差は消えた。SW_POLL の差は D13（切替のあとの NOT READY）なので残る。
- 大きさ（text + data、43c5f4b4 → 383a2ccb）：4E −300、2E（`DEFMT_LOG=off`）−32、2E `release-z` の `resident,sd-fast` ±0（116,660 B、上限 122,368 B）。512 バイトの IDENTIFY を組み立てる処理が無くなった分減った。
- 未対応：IDENTIFY のあとの IRQ_REASON（純正 0x03、未設定）、メディアが無いときの CD_READ でセンスキーを立てない（以前から）、REQUEST SENSE（0x03）の ASC。続きの作業（D13・D5・D12）で扱う。
- 信頼度：ホストテストと比較で確認済み。実機では未確認。
- 関連：R123、R124、`common/discimg/src/atapi.rs`、`common/discimg/tests/atapi.rs`、`mcu/netgd/src/ide.rs`、`mcu/netgd/src/gdi.rs`、`common/discimg/examples/expect.rs`、`tools/netgd-expect/test_expect.py`。

### R126 切替のあとの NOT READY・CHECK のレジスタ・中身の無いフォルダを純正に合わせた（D13・D5・D12）（Opus）

- 担当：Opus（サブエージェントが実装、メインがホストテストを再実行して確認）。ブランチ `stock/leadout-asc-repeat`、コミット `805e98b4`（親 383a2ccb）。3 件は共通の関数（`finish_check`）に依存するので 1 コミット。
- **見つかったこと**：試験用 SD の `GDEMU.ini` は `open_time = 150`、`detect_time = 150`（GDmenu v0.6 の雛形）。純正で測った「約 150 ms + 約 150 ms」は、この INI の値そのものである可能性が高い。
  キーが無いときに純正がどれだけ待つかは未測定（公式の既定値とされる 500 / 250 も未確認）。
- 結論：
  - **D13（切替の窓）**：マウントを試すたび（`52 82`・`52 81`・ボタン・0xE0 の MOUNT・LOAD・WSESSION_END）に窓を開く。
    open 段階 = 2/3A/00、detect 段階 = 2/04/01、窓のあとの最初のコマンドで 6/28/00 を 1 回、そのあと READY。イメージが無ければ窓のあとも 2/3A/00。
    時間は、GDEMU.INI がキーを設定していればその値、無ければ純正の実測値の 150 + 150 ms（`discimg::atapi::SWAP_OPEN_MS`・`SWAP_DETECT_MS`）。`swap_delay_ms` は `Ini::swap_window_ms` に置き換え。
    窓の中とディスクなしのときの答えは `not_ready_answer`（純正の 06・07 の記録どおり）：TUR・REQ_STAT・GET_TOC・REQ_SES 0・GET_SCD・CD_READ・CD_PLAY は NOT READY（0x11/0x20）、
    REQ_SES 1 以上は ILLEGAL（0x11/0x50）、REQ_MODE・REQ_ERROR・0x52・0xE0 などは通常どおり。判定は `handle_packet` の入口の 1 か所（`drive_not_ready`）。
    SECNR の状態は open（6）→ busy（0）→ pause（1）か no disc（7）（**推測**。gdprobe は SECNR を記録しない）。ハードリセット・EJECT・WSESSION_BEGIN で打ち切る。
    `APPLY_SWAP_WINDOW`・`READY_AT`・`media_ready` は削除。`expect` は時間を模擬せず、状態の変わる行を並べる（`t_ms` は `-`）。
  - **D5（CHECK のレジスタ）**：パケットデバイスの ATAPI の CHECK はすべて status 0x11・err = センスキー << 4、センスキーを保留（`finish_check`・`finish_illegal`）。
    REQ_SES の範囲外はキー 5。0x52・0xE0 の拒否は 0x54 → 0x50、MEDIUM ERROR は 0x34 → 0x30。ATA の ABRT（IDENTIFY DEVICE、未知の ATA コマンド）とセカンダリ（ディスク）は変更なし。
    IDENTIFY PACKET のあとに IRQ_REASON 0x03（R125 の残り）。
  - **D12（中身の無いフォルダ）**：番号のフォルダはあるがマウントできるイメージが無い（または解析に失敗する）とき、`52 82 n` を 0x50 で受け付けてディスクを外し、窓のあとは「ディスクなし」。
    `load_by_name` がフォルダを先に `remember()` するので、`52 81` とボタンは先へ進める。`EMPTY_SLOT` と `discimg::slot::swap_allowed` でボタンが効き続ける（R18 の欠陥 1 の再発防止。EJECT・WSESSION・ディスクなしでの最初のディスク書き込みで解除）。
    番号のフォルダが無いときは従来どおり断り、前のイメージを残す。純正が拒む GDI の形（D11）は受け付けたまま。
- テスト：期待値を先に純正の値にして失敗を確かめてから実装（PLAN の決まり）。`common/discimg` 131 件、`common/gamecfg` 31 件、`common/lzma` 5 件、`test_expect.py` 11 件（1 件スキップ）、
  `tools/gdprobe/tests/test_compare.py` がすべて通過（メインでも discimg・gamecfg・lzma・test_expect を再実行して確認）。netgd の警告 0 件は変わらず。
- 比較（`stock_20261121_04_img3-7.txt`、`--only-common`）：230 → 200 行。SW_POLL・img=7 のすべて・REQ_SES の範囲外の差が消えた。残りは D2・D4・D8〜D11・D15（範囲外か、方針で残したもの）。
- 大きさ（text + data、383a2ccb → 805e98b4）：4E +664（165,236）、2E（`DEFMT_LOG=off`）+708（123,968）、2E `release-z` の `resident,sd-fast` +500（117,160 B、上限 122,368 B まで残り 5,208 B）。bss +24〜32 B。
- 実機で気をつける点：
  1. SECNR の OPEN（6）・BUSY（0）は推測。ゲーム中のボタンでの切替で、ゲームが「ふたが開いた」と受け取る可能性がある（純正も同じだと推測しているが未確認）。
  2. openMenu の `cdrom_reinit` は約 300 ms の NO_DISC のあと DISC_CHG を 1 回受ける見込み（待つ上限は 10 秒。INI で 5000 + 5000 を設定するとちょうど境目）。
  3. WSESSION_END と LOAD のあとにも約 300 ms の窓がある。netgd-recv の再試行は UA のときだけだが、0xE0 は窓の中でも答えるので問題ないと見ている。
  4. SRST と DEVICE RESET では窓を打ち切らない（ハードリセットのときだけ）。
  5. スタックの増え方は未測定（async の階層が 1 つ増えた）。
- 未確認（実機で確かめること）：キーの無い GDEMU.INI での純正の切替の時間、INI の値を変えたときに純正の時間が変わるか、存在しない番号への切替の純正の動き。
- 信頼度：純正の値は確認済み（実機）。NetGD の動きはホストのテストと予測だけで、実機では未確認。SECNR の値と、キーが無いときの時間は推測。
- 関連：R13、R18、R21、R119〜R125、`common/discimg/src/atapi.rs`・`slot.rs`、`common/gamecfg/src/ini.rs`、`mcu/netgd/src/ide.rs`・`gdi.rs`・`button.rs`、`tools/netgd-expect/README_ja.md`。

### R127 R125・R126 のコミット番号の訂正と、2E のスタックの静的な見積もり（Opus）

- **訂正**：R125・R126 のコミット `383a2ccb`・`805e98b4` は、main に入れる前に rebase したので、main では **`1e69ad2e`（R125）・`ad9f9720`（R126）**。内容は同じ。
- 担当：Opus（サブエージェントが解析、メインが確認）。問いは、R126 で非同期の呼び出しが 1 段深くなった 2E（ATSAM3U2E）で、スタックが足りるか。
- 方法：nightly の `-Z emit-stack-sizes` は使わず（何もインストールしていない）、DreamSDK の `arm-eabi-objdump -d -C` で逆アセンブルし、各関数のプロローグ（`push`・`stmdb`・`sub sp`）からフレームを、
  `bl` と関数の先頭への `b.w` から呼び出しグラフを作って、4 つのタスクの poll・`SysTick`・`ID_PIOA`・`main` から最も深い経路を探した。動的な SP 操作は 0 件。
  比較のため 43c5f4b4 も一時的な worktree で同じ条件でビルドした（削除済み）。スクリプトは scratchpad の `stack\stk.py`。
- 結論：
  - **確保されているスタック**（`link/sam3u2e.x`・`sam3u2e_resident.x`：`_stack_start = 0x20004000` から `__sheap` まで、ガード無し）：
    release `sam3u2e` = 7,536 B（43c5f4b4 は 7,568 B）、release-z `sam3u2e,resident,sd-fast` = 7,128 B（同 7,168 B）。PLAN A-1 の「約 7.9 KB」は今のビルドには当てはまらない。
  - **最も深い経路**：IDE タスクの poll（48）→ `sweep`（576）→ `handle_packet`（112）→ `load_media`（88）→ **`gdi::load_default`（1,208）→ `gdi::load_by_name`（3,280）** → `gdi::parse`（704）
    → … → `fat::lookup`（784）→ `memcpy`、合計 7,168 B（release）。release-z では 6,768 B（`load_by_name` 3,496 B）。
  - **R11・R21 の「約 5.1〜5.3 KB」は `load_by_name` から下だけを数えた値**で、呼び出し側の約 2 KB（poll から `load_media` まで約 0.8 KB、`load_default` 1.2 KB）が抜けていた。
    同じ数え方では 43c5f4b4 → ad9f9720 で release +8 B、release-z −8 B。IDE の経路全体では release +16 B、release-z −8 B。**R125・R126 の影響は数十バイト**。
  - 割り込みの優先度は設定されておらず（すべて 0）入れ子にならない。例外フレーム + 一番重いハンドラで最大 108 B と見積もった。
  - **余裕**：release = 7,536 −（24 + 7,168 + 108）= **236 B**、release-z の IDE 経路 = **228 B**、release-z の起動時の main タスク = 420 B。
  - async の状態はタスクの静的領域（`ide_task::POOL` 904 B、+8 B）に置かれ、スタックとは別。
- 危険：マウントの経路があと約 230 B 増えると、静的な最悪値が確保量を超える。ガードが無いので、溢れると下の静的データを黙って壊す
  （`__sheap` のすぐ下は `defmt_rtt::BUFFER` 1,024 B で、`DEFMT_LOG=off` では書かれないので実際にはクッションになっている可能性が高いが、偶然に頼っている）。
- 改善案（コードは未変更）：(1) `load_default` は「マウントする名前を決めて返す」だけにして、呼び出し側が `load_by_name` を 1 回だけ呼ぶ（約 1.2 KB 減）。
  (2) `load_by_name` の中の `VolumeManager` と 512 B のブロックキャッシュを static に移す（0.5〜1 KB 減）。
  (3) `DEFMT_LOG=off` のとき defmt の RTT バッファを小さくする、`flip-link` を有効にして溢れたら HardFault にする、起動時にスタックを既知の値で埋めて最高水位を BBA などで読めるようにする。
- 信頼度：フレームの値は高い（プロローグから正確に読める）。呼び出しグラフは同時に起きない組み合わせも含むので、多めに出る方向。間接呼び出し（waker の vtable、`walk_dyn` のクロージャ）は最大の経路を変えない。実機では未確認。
- 関連：R11、R21、R89、R125、R126、`docs/PLAN.md` A-1、`mcu/netgd/src/gdi.rs`。

### R128 純正は存在しない番号への切替でフォルダ 01 をマウントする（Opus）

- 担当：Opus。問いは R126 で未確認だった、番号のフォルダそのものが無いときの純正の `52 82 n`。
- 方法：試験用 SD（01〜09 だけ）のまま、gdprobe を `images=50,3`、`return_to=2` で実行。
- 記録：`docs/research/probe-records/stock_20261122_09_missing-folder.txt`（`abort=0`）。
- 結論：
  - `52 82 50` は即座に完了（0x50）し、ほかの切替と同じく 2/3A/00 → 約 174 ms 2/04/01 → 約 304 ms 6/28/00 → 約 335 ms READY。
  - マウントされたのは **フォルダ 01 の GDmenu**：GET_TOC = データトラック 2 本（FAD 150、FAD 12025）、REQ_SES_0 = `01 00 02 00 30 27`（セッション 2、lead-out FAD 12327）。
    `common/discimg` の `inspect` で `01\GDmenu_v0.6.cdi` を読むと、トラック 2 が LBA 11875（FAD 12025）・302 セクタで、lead-out は FAD 12327。完全に一致。
  - そのあとの `52 82 3` も普通に 03 をマウントした。
  - **NetGD（R126）は、番号のフォルダが無いと切替を断って前のイメージを残すので、純正と違う**。
  - SD の `GDEMU.ini` は `reset_goto = 1`。純正が「01」を選んだのか「reset_goto の番号」を選んだのかは、この試験では区別できない（R129 で切り分け）。
- 信頼度：確認済み（実機）。
- 関連：R13、R123（D12）、R126。

### R129 純正の切替の時間は GDEMU.ini の値に従う。存在しない番号は reset_goto によらず 01（Opus）

- 担当：Opus。問いは (1) R126 の推測「純正の 150 ms + 150 ms は GDEMU.ini の値」が正しいか、(2) R128 の「存在しない番号 → 01」が `reset_goto` によるものか。
- 方法：試験用 SD の `GDEMU.ini` を `open_time = 150`・`detect_time = 150`・`reset_goto = 1` から `open_time = 600`・`detect_time = 300`・`reset_goto = 2` に変えた
  （元の内容は `H:\NetGD_probe_sd\GDEMU.ini.orig` と scratchpad に控えた）。最初は `reset_goto = 3` にしたが、合成データの 03 は起動しないので、電源を入れてもメニューが出なかった（ユーザーの報告）。2 に直して実行。
  gdprobe は `images=3,50`、`return_to=2`。
- 記録：`docs/research/probe-records/stock_20261122_10_ini-600-300.txt`（`abort=0`）。
- 結論：
  - **切替の時間は INI に従う**：03・50・02 のどれも、2/3A/00 が約 608〜623 ms、2/04/01 から 6/28/00 までが約 300 ms、そこから約 30 ms で READY（03 = 932 ms、50 = 952 ms、02 = 956 ms）。
    150 / 150 のとき（R119）の約 150 ms・約 150 ms・約 30 ms と同じ形で、`open_time` と `detect_time` がそのまま 2 つの段階の長さになっている。
    **NetGD（R126）の「INI がキーを設定していればその値」は純正と同じ**。キーが無いときの純正の値はまだ未測定（R126 の 150 + 150 ms は推測のまま）。
  - **存在しない番号は 01**：`reset_goto = 2` でも、`52 82 50` のあとマウントされたのは GDmenu（GET_TOC = FAD 150・12025、REQ_SES_0 = `01 00 02 00 30 27`）。
    **純正は、番号のフォルダが無いとき `reset_goto` によらずフォルダ 01 をマウントする**。NetGD（R126）は断って前のイメージを残すので、直す（R132）。
  - `reset_goto` は、電源投入時・リセット時に読み込むフォルダ。起動できないフォルダにすると、メニューが出なくなる（注意）。
- 信頼度：確認済み（実機）。
- 関連：R119、R126、R128。

### R130 切替のあとのドライブの状態とヘッドの位置を純正に合わせた（D2・D4）（Opus）

- 担当：Opus（サブエージェントが実装、メインがホストテストを再実行して確認）。worktree `H:\OpenGDEmu-d2d4`、ブランチ `stock/state-head`、コミット `02732bad`（main ad9f9720 から）。
- 問い：純正の REQ_STAT・REQ_SES バイト 0・GET_SCD が示す状態と位置は、電源投入後と `52 82 n` の切替後でどう違い、NetGD をどう合わせるか（R123 の D2・D4）。
- 純正：電源投入後（切替の前）は待機 02・トラック 1・FAD 150（`stock_20261121_02.txt`・`05`・`06` の img=0：`02 2f 01 01 01 00 00 96`）。
  切替後は一時停止 01。位置は GDI がトラック 3 の先頭（03 は `01 8f 41 03 01 00 b0 5e`、GET_SCD_1 `00 15 00 0e 41 03 01 00 00 00 00 00 b0 5e`）、CDI がトラック 1・FAD 150（`01 2f 01 01 01 00 00 96`）。
  GET_SCD のオーディオ状態はどちらも 0x15。REQ_SES_0 のバイト 0 も切替後は 01。
- 結論（NetGD）：
  - `common/discimg`：`idle_fad(tracks, is_cdi, switched)` を追加（切替後の GDI = トラック番号 3 以上の最初のトラックの開始 + 150、それ以外と電源投入後 = 150）。
    `drive_status`・`req_stat_reply`・`head_position` が、CD-DA を始めていない状態の状態と位置を受け取るようにした（再生・一時停止・終了・エラーは従来どおり）。
  - `ide.rs`：`IDLE_STATUS`（初期値は待機）と `SWITCHED` を追加。`mounted()`（`mount_named`・`load_media`・ボタン・0xE0・reset_goto・取り出し後の再マウントが通る）で一時停止・切替済みにする。
    起動時のマウントは `mounted()` を通らないので待機のまま。DEVICE RESET の SECNR も同じ状態を使い、CD_SEEK の停止で待機に戻す。
  - 電源投入時に GDI を起動した場合は待機・トラック 1・FAD 150 とした（純正の電源投入時の記録は CDI だけ。推測）。CD_READ では状態も位置も変えない（読み出しのあと切替もリセットも挟まずに取った REQ_STAT が記録に無い）。
- テスト：純正のバイトを固定するテスト 3 件を追加。`common/discimg` 134 件・`test_expect.py` 11 件（1 件スキップ）がすべて通過（メインでも再実行）。
- 比較（`stock_20261121_04_img3-7.txt`、`--only-common`）：200 → 187 行（img=3 の REQ_STAT・REQ_SES_0/1・GET_SCD_0/1、img=4・5 の REQ_STAT・REQ_SES_0〜2 が消えた）。
- 大きさ（text + data、ad9f9720 → 02732bad）：4E +224、2E +228、2E `release-z` の `resident,sd-fast` +12（117,168 B、上限 122,368 B）。
- 残った差：Dreamcast をリセットして BIOS がもう一度起動したあとの img=0（記録 03・07・08）は、純正が一時停止・トラック 2・FAD 0x05017A（lead-out − 2）を返す。再現の規則が分からず、モデルにしていない。
  CD_SEEK の種類 4 では SECNR だけ一時停止にする（以前から）。
- 信頼度：記録との一致はホストで確認済み。電源投入時の GDI の扱いは推測。実機では未確認。
- 関連：R117、R119、R123、`common/discimg/src/atapi.rs`、`mcu/netgd/src/ide.rs`、`common/discimg/examples/expect.rs`。

### R131 イメージのマウント経路のスタックを約 2 KB 減らした（R127 の改善案）（Opus）

- 担当：Opus（サブエージェントが実装、メインが差分の範囲とホストテストを確認）。ブランチ `stock/state-head`、コミット `f590c961`（親 02732bad）。変更は `mcu/netgd/src/gdi.rs` だけ。
- 問い：R127 で余裕が約 230 B しかなかった 2E の最も深い経路を、動作を変えずに減らせるか。
- 結論：減らせた。原因は、インライン展開された `VolumeManager`（512 B のブロックキャッシュ込み、約 1 KB）が `load_default`・`load_by_name`・構文解析で重なっていたこと。
  - R127 の案 1（呼び出し側が `load_by_name` を 1 回だけ呼ぶ）は、「候補ごとに失敗したら次へ」（選択中の名前 → `GDEMU.CFG` の `image=` → フォルダ 01）と合わないので不採用。
  - `load_default`：候補名をインライン展開しない `default_name()`（`enum DefaultSource`）から、前の候補が失敗したときだけ順に取る。順序・フォールバック・警告は同じ。1,208 → 256 B。
  - `load_by_name`：`resolve_name()`（`walk_to`・`remember`・`locate_image`、戻るときにカードを閉じて `ImageRef` を返す）と `load_image` に分け、どちらも `#[inline(never)]`。
    3,280 → 336 B（代わりに `load_image` が 1,928 B、release-z 2,160 B だが、`resolve_name` とは重ならない）。`remember` が画像を探す前という順序とエラーの種類は同じ。
  - static 化（R127 の案 2）は不要だったので使っていない（BSS も増えない）。
- スタック（R127 と同じ静的解析、割り込み分 108 B を引いた余裕）：
  release 2E は最悪経路 7,168 → 5,200 B、余裕 260 → **2,228 B**。release-z 2E は 6,768 → 4,800 B、余裕 252 → **2,220 B**。起動時のマウントは 7,016 → 5,048 / 6,576 → 4,608 B。
- 大きさ（text + data）：4E −4、2E release +64、2E `release-z` の `resident,sd-fast` −20（117,148 B、上限 122,368 B）。
- テスト：`common/discimg` 134 件と `test_expect.py` がすべて通過（メインでも discimg を再実行）。netgd の警告 0 件は変わらず。
- 動作上の注意：`resolve_name` から戻るときにカードを閉じ、`load_image` が開き直す（読むだけなので書き込みは起きないはず）。ブロックキャッシュを引き継がないので、ルート付近の SD 読み出しが 1〜数ブロック増えるかもしれない。どちらも実機では未確認。
- 信頼度：ホストのビルドの静的解析とホストテストで確認。実機は未確認。間接呼び出しの先は数えていない。
- 関連：R11、R21、R127、`mcu/netgd/src/gdi.rs`（`load_default`・`default_name`・`load_by_name`・`resolve_name`・`load_image`）。

### R132 存在しない番号への切替でフォルダ 01 をマウントするようにした（R128・R129 の反映）（Opus）

- 担当：Opus（サブエージェントが実装、メインがホストテストを再実行して確認）。ブランチ `stock/state-head`、コミット `00e1ed5c`（親 f590c961）。
- 結論：
  - `discimg::slot::mount_target(n, exists)` を追加：n のフォルダがあればそれ、無くて 1〜999 なら 01、01 も無ければ「ディスクなし」、999 を超える欠番と 0 は従来どおり（0 = 既定に戻す、999 超 = 拒否）。
  - `ide.rs` の `stage_folder` が使う。01 があれば通常の `mount_named` に渡すので、切替の窓・切替後の一時停止・IP.BIN の先読みはほかの切替と同じ。01 が選択中のフォルダになり、ボタンと `52 81` は 01 から進む。
    01 にマウントできるイメージが無ければ D12 の「ディスクなし」。01 自体が無ければ「ディスクなし」にし、選択は切替の前のまま残す（ボタンが効かなくなるのを避ける NetGD の判断。純正は未調査）。
  - `52 82 0`・`52 81`・0xE0・`52 00` は変更なし。
- テスト：期待値を先に純正の動きに変更（`test_expect.py` の「欠番は断られる」を「欠番は 01 をマウント」に）。`common/discimg` 137 件（3 件追加）、`test_expect.py` 13 件（1 件スキップ）がすべて通過（メインでも再実行）。
- 比較（`stock_20261122_09_missing-folder.txt`、`images=3,50`、`--only-common`）：img=50 の差 50 → 39 行。SW_CMD・SW_POLL・TOC・REQ_SES・REQ_STAT・GET_SCD が一致。
  残りは CD_READ のバイト 1（純正は GDmenu の CDI に 0x24 を 5/64/00 で断り、0x10 で 2,352 B。D8〜D10）と GDEMU_VERSION（D15）で、以前からの差。
- 大きさ（text + data、f590c961 → 00e1ed5c）：4E +204、2E +80、2E `release-z` の `resident,sd-fast` +28（117,176 B、上限 122,368 B まで残り 5,192 B）。警告の増加なし。
- 未確認：01 が無いカード、999 を超える欠番の純正の動き（gdprobe の `images=` は 1〜999 だけ）。欠番のときはカードのルートを 2 回走査する。実機では未確認。
- 関連：R126、R128、R129、`common/discimg/src/slot.rs`、`mcu/netgd/src/ide.rs`、`tools/netgd-expect/expect_sd.py`。

### R133 スタックの最高水位を実機で読む仕組み（機能 `stack-hw`）と、R130〜R132 のコミット番号の訂正（Opus）

- **訂正**：R130〜R132 のコミットは main に入れる前に rebase したので、main では **`42028c49`（R130）・`d19775e2`（R131）・`b712f170`（R132）**。内容は同じ。
- 担当：Opus（サブエージェントが実装、メインが差分の範囲とホストテストを確認）。ブランチ `feat/stack-highwater`、コミット `a435063c`（親 b712f170）。
- 問い：PLAN A-1 のスタック（R127・R131 の静的な見積もり）を、動作を変えずに実機で測れるようにできるか。
- 結論：cargo の機能 **`stack-hw`（既定はオフ）** を付けたときだけ入る形にした。
  - **塗る**：`main` が `embassy_atsam3::init` の直後に、`__sheap` から「MSP − 32 B」までを `0xC5C5C5C5` で埋める（`mcu/netgd/src/stack.rs`）。
    `#[pre_init]` にしないのは、リセット直後の 4 MHz では数 ms かかる・`.data`/`.bss` の初期化前に Rust を動かすことになる・resident の VTOR を書く pre_init に触らずに済むため。
    `__sheap` より下（`defmt_rtt` のバッファを含む静的変数）は触らない。常駐部からの引き継ぎは GPBR とフラッシュだけで RAM には無い（`docs/design/resident-app-contract.md` 2-5 M1）。
  - **読む**：純粋なクレート `common/stackmark` が `__sheap` から上へ、最初に塗りの消えた語を探す（ホストテストあり）。
    `0xE0` のサブコマンド 9（STACK、読むだけ）が 20 バイト（`"NGSK"`、形式 1、reserved・used（最高水位）・unpainted、u32 LE）を返す。VERSION の機能バイトの bit 3（0x08）が STACK の有無。
    機能なしのファームではサブコマンド 9 は従来どおり ILLEGAL REQUEST。`0x52` と gdprobe は変えていない。
  - **画面と記録**：netgd-menu の情報画面（X）に `Stack  N of M bytes used`（超えたら ` OVERRUN`）、netgd-recv が `NGD:HELLO` のあとに `NGD:STACK ...` の 1 行。どちらも bit 3 があるときだけ送る。
- 既定にしない理由：2E `release-z` の `resident,sd-fast` はコードが +212 B でも、512 B 境界への詰め物でイメージが +512 B（117,676 B、上限 122,368 B）。2E release は +388 B。起動時に RAM へ書く約 0.2 ms も既定では足さない。
- 大きさ：機能なしは b712f170 と同じ（2E の 2 種は bin の SHA1 が一致。4E は大きさが同じで、defmt の番号の 67 B だけ違う）。機能ありは 4E +440、2E release +388、2E release-z +500、bss +8（2E release-z の reserved は 7,120 B）。
- テスト：`common/stackmark` 5 件、netgd-menu 77 件、netgd-recv 53 件、netgd-send 108 件がすべて通過（メインでも stackmark・netgd-menu・netgd-recv を再実行）。KOS 向けのビルドはしていない（C はホストの gcc でコンパイル）。CI のホストテストに stackmark を追加。
- 実機での読み方：`stack-hw` 付きでビルド・書き込み → 測りたい操作 → 電源を切らずにメニューに戻る → 一覧で X → `Stack` の行を読む（または netgd-recv のジョブの `NGD:STACK`）。比べる相手は R131 の 5,200 B（release）・4,800 B（release-z）。
- 限界：確保しただけで書かなかった分は数えない（小さめに出る）。塗らなかった上端は「使用済み」に数える。値はリセット以降の最大で、本体のリセットで MCU もリセットされるかは未確認。
- 信頼度：ホストテストとビルドは確認済み。実機での塗りと値は未検証。
- 関連：PLAN A-1、R127、R131、`mcu/netgd/src/stack.rs`・`main.rs`・`ide.rs`、`common/stackmark/`、`tools/netgd-menu/README_ja.md`（「スタックの最高水位を読む」）、`tools/netgd-recv/README_ja.md`。

### R134 CD_READ の期待セクタ種別の検査を純正に合わせた（D8・D9）（Opus）

- 担当：Opus（比較のサイドセッションが実装、メインがホストテストを再実行して確認）。ブランチ `atapi/cdread-type-check`、コミット `bd50704c`（main b712f170 から）。ユーザーの指示で取り込み。
- 純正（記録 10 回：dcload-ip、GDI 03・08、CDI 04・05、01 の GDmenu）：CD_READ のバイト 1 は、`0x20`（指定なし）はどちらも読める、`0x24`（Mode 1）は GDI で読めて CDI では CHECK 5/64/00、
  `0x28`（Mode 2 Form 1）は CDI で読めて GDI では CHECK 5/64/00、`0x10` はどちらも 2,352 B。7 セクタ読み（IP_READ）でも同じ。
- 結論：`common/discimg` に判定関数と ASC 64/00 を追加、`ide.rs` は読める範囲を調べる前に判定する。`expect.rs` も同じ判定を使う。古い「フラグを見ない」テストは純正の規則に書き換えた。
  音声トラックと、純正で試していない種別は、これまでどおり読ませる。`0x10` の 2,352 B（D10）は未対応のまま。
- 比較（`--only-common`）：記録 04 は 187 → 20 行、05 は 10 → 8 行、06 は 32 → 30 行。新しく増えた差は無い。残りは D10・D11・D14・D15。
- テスト：`common/discimg` 全通過（メインでも再実行）、`test_expect.py` 13 件（1 件スキップ）。
- 大きさ（text、main との差）：4E −44、2E +72、2E `release-z` の `resident,sd-fast` +516（上限まで残り 4,696 B。関数として説明できるのは `handle_packet` の +232 だけで、残りは配置の差と見ているが未確認）。
- 影響：CDI で Mode 1 を決め打ちして読むソフトは読めなくなる（純正と本物の GD-ROM ドライブも同じ）。R118・R123 で保留にしていたのは、今動くものを壊す方向の変更だったため。
  GD-ROM と CDI の両方で純正の規則を確かめた（R119）ので、取り込んだ。
- 信頼度：純正の値は確認済み（実機）。NetGD 側はホストテストと予測だけで、実機では未確認。
- 関連：R118、R119、R123、`common/discimg/src/atapi.rs`、`mcu/netgd/src/ide.rs`、`common/discimg/examples/expect.rs`。

### R135 GDEMU.ini に時間のキーが無いとき、純正の切替の窓は 500 + 250 ms（NetGD の既定値を修正）（Opus）

- 担当：Opus。問いは R126 で推測のままだった、`open_time`・`detect_time` が無いときの純正の切替の時間。
- 方法：試験用 SD の `GDEMU.ini` を `reset_goto = 2` の 1 行だけにして、gdprobe を `images=3,4`、`return_to=2`、`cdread_flags=0x20` で実行。
- 記録：`docs/research/probe-records/stock_20261122_11_ini-no-time-keys.txt`（`abort=0`）。
- 結論：03・04・02 のどれも、2/3A/00 が約 506〜515 ms、2/04/01 から 6/28/00 までが約 250 ms、そこから約 30 ms で READY（786〜795 ms）。
  **キーが無いときの純正の値は open 500 ms・detect 250 ms**（GDEMU の説明書きにある既定値と同じ）。150 / 150（R119）・600 / 300（R129）と合わせて、純正は INI の値を、無ければ 500 / 250 を使う。
- NetGD の修正：R126 で推測で入れた既定値 150 + 150 ms を **500 + 250 ms** に（`common/discimg/src/atapi.rs` の `SWAP_OPEN_MS`・`SWAP_DETECT_MS`）。
  テストの期待値を先に純正の値に変えて失敗を確かめてから直した（PLAN の決まり）。INI のキーがあればその値を使う動作（`Ini::swap_window_ms`）は変更なし。
  あわせて `examples/expect.rs` の冒頭のコメント（時間と、R134 で古くなった CD_READ の説明）を直した。
- テスト：`common/discimg` 138 件、`common/gamecfg` 31 件、`test_expect.py` 13 件（1 件スキップ）がすべて通過。2E `release-z` の `resident,sd-fast` のビルドが通る（警告の増加なし）。
- 影響：GDEMU.ini に時間のキーが無いカードでは、NetGD の切替のあとの NOT READY が約 300 ms から約 750 ms に延びる（純正と同じ）。
- 信頼度：純正の値は確認済み（実機）。NetGD はホストテストとビルドだけ。
- 関連：R119、R126、R129、`common/discimg/src/atapi.rs`、`common/discimg/tests/atapi.rs`、`common/gamecfg/src/ini.rs`。

### R136 AG16K の公開資料の追加調査（ピン探し用の回路のため）（Sonnet）

- 担当：Sonnet（ウェブ調査、ファイルは編集していない）。メインの Opus が要点を確認し、ピン探しの回路を作っているサブエージェントに渡した。
- 問い：`docs/design/g1-ag16k-port.md` 2-4 の方法 2（ピン探し用のビットストリーム）に必要な、AG16KDDF256 のボール表・PS のタイミング・内蔵の発振器・BSDL は公開されているか。
- 結論：
  - **ボール表**：公式のピン表（xls）は見つからない。AG16K データシート Rev1.0 の §4 は別冊を参照するだけで、別冊は未公開のよう。archive.org の `agm-micro` にも無い。
    使えるのは既存の `ag16k-config.md` §1-3 の DDF256 マニュアルの目読みだけ。EP4CE15F17 とのピン互換は DDF256 では成り立たない（既存の結論のまま）。データシートには専用クロックピン 15 本・I/O バンク 8 つ・PLL の入力は同じ辺のクロックピンから、とある。
  - **PS のタイミング**：新しい一次資料は無い（データシートは PS を「External Host with Flash Memory」とだけ書く）。MCU から AG10K/16K を PS で流した公開例も無い。
    rodinia の `chips.py` のデバイス ID は AG15K（AG16KSDE176）= `0x01500010`（DDF256 の項目は読めた範囲に無い）。
  - **内蔵の発振器**：Supra のプリミティブに **`alta_osc(input i_osc_enb, output o_osc)`** がある（rodinia が写した `alta_lib.v`・`alta_sim.v`。シミュレーションでは `i_osc_enb == 0` のときだけ発振）。
    周波数と DDF256 で配置できるかは不明。`alta_ufm` などにも `o_osc` があり、UFM のシミュレーションのコメントに 3.33〜5.56 MHz。af・Supra が組合せループ（リングオシレータ）をどう扱うかの記述は無い。
    AG1KLP では PLL が入力クロック無しで自走するという報告（二次資料）と、Yosys が暗黙に入れる `cycloneive_clkctrl` で af が失敗する（明示的にインスタンスすれば通る）という報告がある。
  - **BSDL**：見つからない。JTAG の IDCODE は `0x01500010` と推測（rodinia の device_id から。未確認）。Supra は USB-Blaster で JTAG に接続し、Query でデバイス ID を表示する。
  - **6.0 の FPGA のピン**：公開の解析は見つからない。AGM のビットストリームを読むツールは `pablomarx/rodinia`（`agm-unpack.py`・`agm-explain.py`・`ag16k-wires.json.gz`）。
- 法的な注意：rodinia は Supra の配布物（ALTAGATE の著作権表示あり）の写しを含むので、`alta_lib.v` などはリポジトリに写さない。archive.org の AGM 文書は「CONFIDENTIAL」の透かし付きの写しなので、ボール表の画像も置かない。純正のビットストリームの中身は使わない方針のまま。
- 根拠：AG16K データシート Rev1.0（https://atta.szlcsc.com/upload/public/pdf/source/20221219/4E43D2705D3E0F1E8FB34CC02EF10C1D.pdf）、
  https://archive.org/download/agm-micro/ （`Docs/MANUAL_Supra_6.2.pdf`）、https://github.com/pablomarx/rodinia（`bitstream/chips.py`、`supra/etc/arch/rodinia/alta_lib.v`・`alta_sim.v`、issue #1）、
  https://www.dreamcast-talk.com/forum/viewtopic.php?t=19395（本文は 403、検索の要約のみ）。調査メモは scratchpad の `ag16k-research.md`。
- 信頼度：プリミティブの宣言・デバイス ID は一次資料（Supra の配布物の写し）。周波数・配置可否・IDCODE は不明か推測。
- 関連：R32、R49、R66、R69、R99、R106、`docs/design/g1-ag16k-port.md`、`docs/research/ag16k-config.md`。

### R137 R125〜R135 のファーム変更の独立レビュー（Fable）

- 担当：Fable（読むだけ。テストとビルドで基準が緑であることを確認）。範囲は main の `43c5f4b4..ed4890b3`。
- 結論：**実機への書き込みを止めるべき重大な不具合は無い**。基板を壊す・ドライブが固まる経路、セカンダリ（書き込みディスク）の役割を変える変更も無い。
- 確かな指摘（中〜低）：
  1. 切替の窓の時間が TUR（CHECK、2/04/01）とホストの REQ_ERROR の間で切れると、`drive_not_ready` が REQ_ERROR の処理の先頭で窓を閉じて保留センスを 6/28/00 に上書きし、
     REQ_ERROR が 6/28/00 を返して UA も消す。err 0x60 の CHECK が一度も出ず、純正の並び（2/04/01 → CHECK 6/28/00 → READY）と違う（`ide.rs` の 1648 行付近・1461〜1466 行・1740〜1753 行・1844〜1855 行）。
     修正案：0x03・0x13 では `drive_not_ready` を呼ばない。
- 確度の低い懸念（実機で確かめたい）：
  - a. CHECK を 0x11（DRDY = 0）にしたので、FPGA がコマンド書き込みで DRDY を触らない作り（`fpga/amaranth/hw/ide_device.py` 612〜647 行）では、次の PACKET の CDB フェーズで status が 0x58 でなく 0x18 に見える。純正の CDB フェーズの値は未記録。
  - b. 窓の中の SECNR（OPEN 6・BUSY 0・NODISC 7）は純正のデータに基づかない唯一の部分（R126 で推測と明記）。
  - c. ホストが EJECT した状態で GET_TOC・REQ_STAT・REQ_SES・GET_SCD が NOT READY になった（純正のディスクなしとしては正しい）。
  - d. 起動時のマウントが失敗すると `EMPTY_SLOT` が立たず、ボタンが効かない（`52 81` は効く）。
  - e. `52 82 n` のルート走査中に SD の読み取りが失敗すると「フォルダ無し」扱いになり、01 も無い扱いでディスクを外す（以前は拒否して残していた）。
  - f. REQUEST SENSE（0x03）は ASC/ASCQ を返さない（R125 の既知の残り）。
  - g. CD_READ の種別検査はトラックのモードでなくイメージの種類（`is_cdi`）で判定する。Mode 1 のトラックを持つ CDI の純正の答えは未測定。
  - h. `52 00` のあとに REQ_ERROR が続くと、保留の UA が CHECK として報告されずに消える（以前からの動作）。
- 問題なしと確認したもの：窓の入口（`mounted()` が唯一）と出口、UA の二重発行が無いこと、CHECK のレジスタの経路、NOT READY の関門、空フォルダ・欠番の分岐、
  `resolve_name`/`load_image` の開閉、待機状態とヘッド位置と CD-DA の関係、CD_READ の種別検査（音声トラックは通す）、IDENTIFY PACKET、タスク間の並行性、INI の既定値。
- 対応：指摘 1・d・e と `ini.rs` の古いコメントを直す作業を Sonnet に依頼（ブランチ `fix/review-1`）。a・b・g は実機（gdprobe の記録の追加）で確かめる。
- 関連：R123〜R135、`mcu/netgd/src/ide.rs`、`common/discimg/src/atapi.rs`、`fpga/amaranth/hw/ide_device.py`。

### R138 CD_READ の 2,352 バイト読み（D10）を、既定は無効の機能 `raw-sectors` として入れた（Opus）

- 担当：Opus（比較のサイドセッションが自分の判断で調査・実装し、main に入れた。メインはテストと 2E のビルドを再実行して確認）。main のコミット `f8c891c1`（設計メモ）・`9f78590d`（本体）。ユーザーの指示で push に含めた。
- 設計メモ：`docs/research/d10-d14-raw-sectors.md`（純正が `0x10` の CD_READ と CDI の postgap のセクタ（D14）に返すバイト列を、生成コードと CRC で特定した内容と、実装の見積もり）。
- 結論：機能 `raw-sectors`（既定は無効）を付けると、CD_READ のデータ選択が `0x1_` のとき、2,352 B で保存されたトラックはそのまま、2,336 B で保存されたトラック（CDI の Mode 2）は同期・BCD の MSF・モード 2 のヘッダを前に生成して、
  1 セクタ 2,352 B を返す（純正が試したすべての GDI・CDI と同じ）。ほかのトラックは 2,048 B のまま。機能なしでは `out_sector_bytes()` が定数 2,048 で、動作は変わらない。
  `discimg::atapi` に `cd_read_wants_raw`・`raw_from_stored`・`mode2_raw_header`・`raw_sector`・`expand_raw_in_place`（ブロックの先頭のずれ 0〜511 と 1〜5 セクタで `raw_sector` と照合するテスト）。
  `ide.rs` は 1 回の要求について `RAW_OUT` を持ち、ステージング・キャッシュの確認・DMA・PIO のすべてで `out_sector_bytes()` を使う。2,352 B の読み出しの前後ではキャッシュを捨て、先読みはしない。
- 比較：`expect.rs --raw-sectors` の予測と純正の記録 04・05 で 20 / 8 → 17 / 6 行。予測に `compare --manifest` で 2,106 件一致、不一致 0。
- 大きさ（機能あり）：4E +1,664、2E +1,220、2E `release-z` の `resident,sd-fast` +1,008（上限まで残り 3,684 B）。機能なしは変化なし（メインで 2E `release-z` のビルドが通ることを確認）。
- テスト：`common/discimg` 全通過・`test_expect.py` 13 件（1 件スキップ）（メインで再実行）。
- 信頼度：ホストテストと予測で確認。実機では未確認。サイドセッションが、メインの依頼なしに main に取り込んだ（以後、取り込みはメインが確かめてから行う）。
- 関連：R123（D10・D14）、R134、`docs/research/d10-d14-raw-sectors.md`、`mcu/netgd/Cargo.toml`（`raw-sectors`）。

### R139 独立レビュー（R137）の指摘のうち小さな 4 件を直した（Opus）

- 担当：Opus（Sonnet のサブエージェントが実装、メインがホストテストを再実行して確認）。ブランチ `fix/review-1`（9f78590d から）、コミット `33440c5b`・`2b9bd8d6`・`209a5759`・`4bf3ba8e`・`10b2c33b`（コメントの番号を R139 に）。
- 結論：
  1. **センス読み出しと切替の窓**（R137 の指摘 1・h）：`discimg::atapi::advances_swap_window` が 0x03（REQUEST SENSE）・0x13（REQ_ERROR）で false を返し、この 2 つでは窓を進めも閉じもしない（次の通常コマンドで閉じ、そこで CHECK 6/28/00）。
     また `sense_read_clears_ua`：センス読み出しが UA を落とすのは、報告したキーが 6 のときだけ（`52 00` のあとの REQ_ERROR が、UA を報告しないまま消していた）。
  2. **起動時のマウント失敗**（R137 の d）：`ide_task` の初めに `EMPTY_SLOT = マウントされていない` を設定し、ボタンが D12 の空フォルダと同じく動く（成功時は変化なし）。
  3. **`52 82 n` の探索中の読み取りエラー**（R137 の e）：`slot::mount_target_checked`・`gdi::folder_lookup` で SD の読み取りエラーと「フォルダ無し」を区別し、エラーなら CHECK（ILLEGAL REQUEST）で断ってディスクを残す（R132 以前と同じ）。本当に無ければ R132 のまま 01。
  4. `common/gamecfg/src/ini.rs` の古い「150 + 150」のコメントを 500 + 250（R135）に。
- テスト：`tests/atapi.rs` 2 件・`tests/slot.rs` 1 件を実装の前に足して失敗を確認（PLAN の決まり）。`discimg` 全通過・`gamecfg` 31・`lzma` 5・`test_expect.py` 13（1 件スキップ）（メインで discimg・gamecfg・test_expect を再実行）。警告は変化なし。
- 大きさ（text + data、9f78590d → 4bf3ba8e）：4E +308、2E +196、2E `release-z` の `resident,sd-fast` +532（118,192 B、上限まで残り 4,176 B）。bss 変化なし。IDE タスクのスタックの静的な見積もり（release-z）4,800 → 4,808 B。
- 変更しなかったこと：`step_folder`（ボタンの前後）の読み取りエラーの扱い、`expect.rs`（時間を模擬しないので影響なし）、窓の時間。R137 の a・b・g は実機で確かめる（プローブの追加を準備中）。
- 信頼度：ホストテストとビルドで確認。`DeviceState`・`handle_packet` 自体はホストでテストできない（判定を `discimg` の純粋関数にしてテスト）。実機では未確認。
- 関連：R126、R132、R135、R137、`mcu/netgd/src/ide.rs`・`gdi.rs`、`common/discimg/src/atapi.rs`・`slot.rs`、`common/gamecfg/src/ini.rs`。

### R140 試験用 SD の GDEMU.ini を元に戻した（Opus）

- 試験用 SD の `GDEMU.ini` を、控えておいた元の内容（`open_time = 150`・`detect_time = 150`・`reset_goto = 1`、`H:\NetGD_probe_sd\GDEMU.ini.orig`）に戻し、MD5 で一致を確認した。
- gdprobe（`images=3`、`return_to=2`、読み出し試験なし）で、切替が 2/3A/00 → 約 149〜160 ms 2/04/01 → 約 299〜310 ms 6/28/00 → 約 330〜345 ms READY に戻ったことを確認
  （`docs/research/probe-records/stock_20261122_12_ini-restored.txt`、`abort=0`）。R119 と同じ。
- 関連：R119、R129、R135。

### R141 D10（`raw-sectors`）の独立レビューと、R137 の a・b・g を実機で確かめる準備（Fable・Sonnet）

- **D10 のレビュー**（Fable、読むだけ）：重大な不具合は無い。
  - 既定のビルド（機能なし）は命令列が完全一致ではないが動作は同じ（`.vector_table`・`.rodata`・`.data`・`.bss` は同一、`.text` は同じ大きさ。中身の違いは `handle_packet`（PIO の `out_sector_bytes()` が await をまたいで future に 2,048 を保存）と `gdi::reload_ini` のレジスタ割り当てだけ。DMA・キャッシュ判定・ステージング・先読みに命令の差は無い）。
  - 機能ありでも、バッファ溢れ・off-by-one・ヘッダの誤りは無い（`expand_raw_in_place` を先頭のずれ 0〜511 × 1〜7 セクタ × 2,352/2,336 の 5,666 通りで総当たり照合。同期 `00 FF×10 00`、BCD の MSF は `lba+150`、モード `02`）。
  - 指摘（低〜中）：音声トラックの扱いが文書（「音声は 2,048 B のまま」、`Cargo.toml`・設計メモ §3.1・R138）とコード（`ide.rs` 2026〜2027 行、格納 2,352 B なら音声でも 2,352 B の PCM を返す）で食い違う。純正の音声トラックへの `0x10` は未確認。
  - ほか：gdprobe の `0x10` は 1 セクタ・PIO だけなので、raw の複数チャンク・非マップ・DMA の経路は実機の試験でも通らない（G1 DMA は 32 B の倍数が前提なので、試すなら偶数セクタ）。raw 読みは IP.BIN の先読みキャッシュも捨てる（設計どおり）。
- **R137 の a・b・g の準備**（Sonnet、ブランチ `feat/gdprobe-more`、コミット `04607ca6`・`3520fd89`）：
  - gdprobe：PACKET の CDB フェーズで DRQ を見たときの ALTSTATUS を `cdbst=` に、SECNR（0xA05F708C、KOS `g1ata.c:90` の `G1_ATA_LBA_LOW`）を `secnr=` に記録（どちらも読むだけ）。
    `SW_POLL` は SECNR だけが変わっても 1 行書く。`compare.py` は 2 つの欄を両方の記録にあるときだけ比べる（古い記録との比較は差にならない）。この PC の DreamSDK でビルドが通る。ホストテスト 50,784 チェックと `test_compare.py` 24 件が通過。
  - mksdcard：`--set variants` にイメージ 10（データのセッションが **Mode 1**、2,352 B の生セクタで保存した CDI。レイアウトは 04 と同じ）を追加。`verify.py` で Mode 1 のセクタも照合する（`verify.py` に文字列の中に本物の改行が入った文法エラーがあり、メインが直した：`3520fd89`）。
    `H:\NetGD_probe_sd_v3` に生成し、08・09・10 がマニフェストと一致することをメインが確認。
  - 実行計画：`tools/gdprobe/README_ja.md` の「R137 の実行計画」と `gdprobe.cfg.r137.example`（`images=4,10,3,7`）。音声トラックへの `0x10`（上の D10 の指摘）も、合わせて確かめる項目に加える。
- 関連：R134、R137、R138、`tools/gdprobe/`、`tools/mksdcard/`。

### R142 ピン探し（設計 2-4 の方法 2）の PC 側の実装（Opus）

- 担当：Opus（サブエージェントが設計・実装）。ブランチ `feat/ag16k-pinfind`（ed4890b3 から）、コミット `5286e8e7`（本体）・`183fc8dc`（WSL で動かすファイルを LF に固定）。未取り込み。
- 問い：`docs/design/g1-ag16k-port.md` 2-4 の方法 2（ピン探し用のビットストリーム + MCU 側）を、基板と Supra なしでどこまで作って確かめられるか。
- 結論：
  - **FPGA 側（`fpga/pinfind/`）**：Amaranth の順序回路。ボールを 1 本ずつ、出力を切ったまま聞く（一度でも Low を読んだボールは飛ばす）→ そのボールだけ出力にして番号のフレームを送る → 次へ。`max_loops` 周（既定 8）で止まり、以後は全出力オフ。
    同時に出力になるのは常に 1 本以下（シミュレーションで毎クロック確認）。符号はパルス幅の比（SYNC = Low 8T + High 1T、ビット = Low 1T か 3T + High 1T）で、中身は番号とその反転。周波数が分からなくても読める。
    専用クロック入力 11 本は、同じフレームで周波数を数えて載せる。クロック源は `alta_osc`（既定、Low で有効と推定）・LUT 31 段のリング・ボール（DCLK を MCU が約 1 MHz で振る）の 3 通り（`src/pf_clock.v`）。
    出力は既定でオープンドレイン（Low だけ出す）。`gen.py` がボール一覧から Verilog・`.asf`・`.sdc` を `build/`（git の管理外）に出す。`build.sh` は WSL + Supra 用（`unshare -rn`、Supra のツリーには書かない）。
  - **ツール（`tools/pinfind/`）**：`mklist.py` が Supra の pinmap からボール名だけを書き出す（2 列目や機能名は写さない。コンフィグ・JTAG・NC・DDR は除く）。`pins2asf.py` が結果から本番の `.asf` を作る（1 本でも欠ければ `NETGD-PROVISIONAL-PINS` の印、終了コード 2）。
  - **復号器（`common/pinfind/`、no_std）**：パルス幅 → ビット → 番号、集計、周波数。sigrok の CSV を読む例もある（CN1 側をロジアナで読む用）。
  - **ファーム（`mcu/netgd` の機能 `pinfind`、既定は無効）**：PS の 5 本以外の全 PIO を入力 + プルアップにしてからビットストリームを流し、DWT で全ピンを見て RTT に出す。最後のフレームから 30 秒か開始から 300 秒で nCONFIG を Low にして止まる。SD への記録は無し。
  - CI に、pinfind のファームのビルド・`common/pinfind` のテスト・ツールのテスト・シミュレーションを追加。
- テスト：`fpga/pinfind/test_pinfind.py` 7 件、`common/pinfind` 17 件（Amaranth のシミュレーションの波形を Rust の復号器で読み、番号・周期・周波数が一致）、`tools/pinfind/tests` 12 件、既存の FPGA シミュレーションがすべて通過。
  既存のファームは 2E の 3 構成と board-v60 がバイト一致、4E は同じ大きさで defmt の番号の 16 B だけ違う。pinfind のビルドは仮のファイルを置いて text 35,384 B、スタックの余裕は約 6.6 KB。
- **未解決（実機の前に決めること）**：
  1. **Dreamcast に付けたまま動かしてはいけない**（Dreamcast が駆動している G1 の線と衝突する）。基板の外での給電方法が未確認で、いちばん大きな未解決点。SWD ヘッダの 1 番から入れる案はレギュレータへの逆流のおそれがあり勧めない。
  2. 専用ファームを SWD で書くと純正ファームは消える。**純正のバックアップ（R43 の fwbackup、ロックされていないこと）が取れてから**でないと実行しない。
  3. `alta_osc` の可否・極性・周波数、リングが af を通るか、DCLK を構成後に使えるか、Supra が `.asf` の I/O 属性を受け付けるかは不明（`build.sh` が切り分ける）。
  4. 残るリスク：VCC に直結されたボールや、相手が High を出している線には、聞いても区別できず Low を出してしまう（1 本あたり数十 ms × 最大 8 周）。
  5. PS の 5 本は v5.5 の仮の値、IRQn（PA22）・RSTn（PA30）の MCU ピンも v5.5 からの仮定。
- 信頼度：シミュレーションとホストテストは確認済み。ビットストリームは未作成、実機は未確認。
- 関連：R32、R49、R57、R106、R136、`docs/design/g1-ag16k-port.md` 2-4、`fpga/pinfind/README_ja.md`。

### R143 ピン探し（R142）の安全・設計レビュー：このままでは実機に流せない（Fable）

- 担当：Fable（読むだけ）。対象はブランチ `feat/ag16k-pinfind` の `5286e8e7`・`183fc8dc`。テスト：`test_pinfind.py` 7 件・`common/pinfind` 16 件（R142 の「17 件」は誤り）が通過。
- 結論：**実行前に必ず直す点が 4 つ**。FPGA の順序回路そのものに欠陥は無い。危ないのは Supra のフローが未検証なこと、設計に入っていないボールの扱い、ファームの例外経路。
  1. 【重大】`af` は位置指定が効かなかった I/O を警告（`placed at pin`）だけで任意の空きボールに置くが、`build.sh` は見ていない（本数の照合は通ってしまう）。`fixio.py` の `alta_io` の `.oe` の極性も未確認。
     逆なら走査対象の全ボールが同時に Low を出し続ける。→ 警告で失敗、配置後の「ポート → ボール」を `balls.txt` と完全照合、できればゲートレベルで「同時に Low は 1 本以下」を確認。
  2. 【重大】G1（DCLK）・G2（DATA0）・C1・D2 や DDR 側のボールが設計に入らず未使用ボールになる（Supra の未使用ピンの既定は不明。Quartus の古い既定は GND 出力）。
     一方 MCU は構成後も PA23 を Low で保持し、PA24 を約 1 MHz で振り続ける（`TOGGLE_DCLK = true`）。未使用が出力なら最長 300 秒衝突する（`ag16k-config.md` C9 の「G1・G2 は構成後に入力に固定」に反する）。
     → これらを明示的な入力（hold）として設計に入れる、`TOGGLE_DCLK` は `ball:` クロックのビルドだけ、構成後に PA23・PA24 を入力へ戻す、未使用ピンの扱いを報告で確定。
  3. 【高】走査中も MCU が LED の PB18 をプッシュプルで High にしている（`main.rs:172`）。「PS の 3 本以外は駆動しない」と矛盾。→ `pinfind` では LED を出力にしない。
  4. 【高】FPGA が動いたままになる経路：CONF_DONE が PB1 でないと MCU は失敗と見て無限に再ロードする／パニック・RTT の詰まり・デバッガ停止で nCONFIG が High のまま（`ball:` クロックではフレームの途中で 1 本が Low のまま固定）／
     `gen.py` が `--max-loops 0` を受け付ける／リセットのたびに 1 回分走る。→ ロード失敗で nCONFIG を Low にして停止、`early_done` は失敗、SysTick の割り込みから独立に期限で nCONFIG を Low、パニック時も Low、`max_loops` は 1〜8、再起動での再実行を GPBR で禁止。
  - ほか【中】：CN1 側の手順で `--drive pp` と `--no-skip-low` を併用すると保護が 2 つ外れる（→ 併用禁止、外付けプルアップで読む）。1 本あたりの Low の時間が長く絶対時間の上限が無い（→ `--no-probes --frames 2 --max-loops 1` から）。
    48 MHz のクロックボールは PCK0 を止めるので見つからない（→ 第 2 段で PCK0 だけ出す）。オープンドレインの立ち上がりに T ≥ 5 µs は足りない（→ 20 µs 以上）。
  - 【設計提案・要検証】逆向きの探し方：FPGA は全ボールを入力にして報告に既知の 1 本（G2 = DATA0 が候補）だけを使い、MCU が自分のピンを 1 本ずつ動かす。FPGA は未知のボールを 1 本も駆動しなくて済む。
- **基板外での給電（提案・要検証）**：純正ファームのまま、無通電で CN1 の電源ピン・U4・Q1・MCU の VDDIO・SWD の 1 番の導通と、各レールと GND の間の抵抗を記録 → Dreamcast に付けた状態でレールの電圧を基板上で測る →
  CN1 の電源ピンに同じ電圧を電流制限つきの電源（100〜150 mA から）で入れ、**純正ファームのまま基板外で起動する予行**をして基準値（電流・電圧）を取る。12 V に触れない、制限の無い電源を使わない、無通電で信号線をつながない、Dreamcast に付けたまま走らせない。
- **最初の実機実行の前に必須**：純正のバックアップ（fwbackup が UNLOCKED → dump → 照合。LOCKED なら実行しない）、PS の 5 本・MSEL1・LED のピンの導通確認、基板外の給電の予行、上の 1〜4 の修正、
  段階を踏む（段階 0 = 出力ゼロのビットストリームで CONF_DONE・電流・構成前後の MCU 全ピンの差分 → 段階 1 = 1〜数本だけ → 段階 2 = 全ボール → 段階 3 = クロック）、実行中は電流制限と記録、SD を抜く。
- 著作権：違反なし（Supra・rodinia のファイル、pinmap、ビットストリームは追跡対象に無い）。
- 対応：1〜6 の修正と段階 0 の用意を Opus に依頼（同じブランチ）。逆向きの方式は設計として検討する。
- 関連：R142、R43、R115・R116、`docs/research/ag16k-supra-build.md` §4-1、`docs/research/ag16k-config.md` C9。

### R144 純正の CDB フェーズの status・切替中の SECNR・Mode 1 の CDI・音声トラックの CD_READ（R137 a・b・g と R141 の実機確認）（Opus）

- 担当：Opus。gdprobe はブランチ `feat/gdprobe-more`（R141）のもの（`cdbst=`・`secnr=` を記録）。試験用 SD に `10`（Mode 1 の CDI）を追加し MD5 で照合。GDEMU.ini は元の内容（150 / 150 / 1）。
- 記録：`docs/research/probe-records/stock_20261122_13_r137-abg.txt`（`images=4,10,3,7`、`abort=0`）、`stock_20261122_14_audio-flags.txt`（`images=3`、`ip_fad=906`、`abort=0`）。
  `compare.py --manifest` で 03〜05（547 件）・08〜10（273 件）・音声（9 件）すべて一致、不一致 0。
- 結論：
  - **a（CHECK のあとの CDB フェーズの status）**：【R147 で訂正：DRDY は直前のコマンドの最終 status に従い、NetGD はすでに同じ。以下の「違う」は誤り】純正も、ディスクが無い（窓の中・空フォルダ）ときの CHECK のあとの PACKET では CDB フェーズの ALTSTATUS が **0x18**（DRDY = 0）。
    一方、ディスクがあるときの CHECK（CD_READ の種別違い 5/64/00）のあとは **0x58**（DRDY = 1）。CHECK の status 自体はどちらも 0x11。
    純正の DRDY は「CHECK を出したか」ではなく「準備できているか（ディスクがあるか）」に従う。**NetGD は FPGA が DRDY を最後に書いた値のまま残すので、ディスクがある CHECK のあとも 0x18 になるはず（違う）**。直すには FPGA（コマンド書き込みで DRDY を「準備できている」に合わせる）かファームの工夫が要る。
  - **b（切替中の SECNR）**：窓の中は `0x06`（OPEN、上位ニブル 0）→ 約 150 ms で `0x00`（BUSY）→ UA のころ `0xX1`（一時停止、上位はディスク形式：CDI 04 = 2、Mode 1 の CDI 10 = 1、GDI 03 = 8）。
    空フォルダは `0x06` → `0x00` → `0x07`（NO DISC）。**NetGD（R126）の推測の状態ニブル（6 → 0 → 1 / 7）は純正と同じ**。窓の中は上位ニブル（ディスク形式）が 0 になる点は要確認（NetGD の実装を見る）。
  - **g（Mode 1 の CDI）**：純正は 10 で `0x24`（Mode 1）を受け付け `0x28` を 5/64/00 で断る。REQ_STAT のディスク形式も **1（CD-ROM）**（`01 1f 01 01 01 00 00 96`）、SECNR も `0x11`。
    **純正は「CDI かどうか」ではなくトラックのモードで判定し、ディスク形式もトラックのモードから決める**。NetGD（R134 の種別検査は `is_cdi`、ディスク形式は CDI = 2）は違う。
  - **音声トラック（R141 の D10 の指摘）**：GDI 03 の音声（FAD 906）で、`0x20`（指定なし）と `0x10` は **2,352 B の PCM** をそのまま返し、`0x24`・`0x28` は 5/64/00。7 セクタの IP_READ（`0x20`）も 2,352 B × 7。
    **NetGD は音声トラックを種別検査で素通しにしていて（R134）、`0x20` で返す大きさも要確認**。
  - img=0（Dreamcast のリセットのあと）の REQ_STAT は再び `01 2f 41 02 01 05 01 7a`（一時停止・トラック 2・lead-out − 2、R130 の残りと同じ）。
- 対応：g と音声の規則（種別検査をトラックのモードで、音声は 0x24/0x28 を断り 0x20/0x10 で 2,352 B、CDI のディスク形式をトラックのモードで）を NetGD に入れる。a は FPGA の変更として扱う。
- 信頼度：確認済み（実機）。
- 関連：R126、R130、R134、R137、R138、R141。

### R145 ピン探しの安全対策（R143 への対応）（Opus）

- 担当：Opus（サブエージェントが実装）。ブランチ `feat/ag16k-pinfind`、コミット `a7a08fea`（PC 側）・`b0b3fcc3`（ファーム）。未取り込み。
- 結論：R143 の 1〜8 と 10 に対応した。
  - `build.sh`：`placed at pin` の警告で止まる。新しい `checkpnr.py` が Supra の出力から「ポート → 実際のボール」を読み、`balls.txt`（SHA-256 も確認）と完全照合する（読めなければ止まる。人が `--placement FILE --placement-regex` を指定）。
    未使用ピンは確かめる代わりに作らない方式：`$SUPRA_HOME` の pinmap をその場で読み、ユーザー I/O になりうるボールが 1 本でも設計に無ければ止まる（例外は `--unused-ok` で名指しし、報告に残す）。任意の `--gate-sim`（配置後のネットリストを Supra のモデルで Icarus Verilog、同時に Low は 1 本以下）。
  - hold：G1・G2・C1・D2・特別な機能のボール・DDR の F10・M10・L11・M11・クロックボールを入力として設計に入れる。入れないのは専用のコンフィグ・JTAG・H4 だけ。
  - `gen.py`：段階 0（出力ゼロ）、最初の実行向けの既定値（2 フレーム・1 周・プローブなし、T ≥ 20 µs）、`max_loops`・`frames` は 1〜8、pp と no-skip-low の併用を拒否。コアに駆動の見張り。
  - ファーム：ロードは 1 回だけで、失敗・`early_done`・量の不足なら nCONFIG を Low にして停止。SysTick の独立の期限（構成 30 秒、走査 120 + 3 秒、段階 0 は 20 + 3 秒）、panic・HardFault でも Low、500 ms 以上 Low の線で停止、GPBR3 でリセット後の 2 回目を禁止、
    構成後に PA23・PA24 を入力へ（DCLK は G1 クロックのときだけ）、LED を出力にしない、`embassy-atsam3` の `no-board-io` で SMC 等を設定しない、段階 0 で構成の前後と保持中の全ポートの PDSR を比べる。起動後 10 秒は FPGA を構成前のまま待つ（ロジアナを付ける時間）。
  - README：§0（必須の前提と段階 0 → 3）、§5（オープンドレイン + 飛ばす + 外付けプルアップ）、§9（逆向き方式の設計メモ）。
- テスト：`test_pinfind.py` 14・tools 14・`common/pinfind` 16・既存のシミュレーション 62 が通過。2E の 3 構成はロードされる中身が変更前と一致（4E は defmt の番号の 13 B だけ違い、ログを切ると一致）。
- 未解決：checkpnr が Supra の配置を読めるか（最初の実行で人が指定する見込み）、gatesim が動くか、hold の割り当てを Supra が受け付けるか、`alta_osc`・リングが通るか、`early_done` の扱い（今は安全側で毎回停止。判断が要る）、`ball:` クロックで MCU が止まる場合、§0 の前提（人の作業）。
- 信頼度：シミュレーション・ホストテスト・ビルドは確認済み。Supra の出力・実機は未確認。
- 関連：R142、R143、`fpga/pinfind/README_ja.md`。

### R146 4 ブランチの取り込み（R139・R141・R142〜R145）（Opus）

- 担当：Opus（メインセッション）。`fix/review-1`・`feat/gdprobe-more`・`feat/stack-highwater`・`feat/ag16k-pinfind` を main にマージ（`482f9198`、push 済み）。ユーザーの承認による。
- 衝突は `build.yaml`・`mcu/netgd/Cargo.toml`・`main.rs` の 3 つで、どれも stackmark と pinfind の両方を残すだけの和。
- 確認：ファームの 9 構成（4E、resident 4E・2E、release-z 2E、2E、2E / v60 + `stack-hw`、`pinfind`）のビルドと、ホストテスト（Rust 10 クレート、gdprobe、mksdcard、netgd-send、pinfind の tools とシミュレーション）がすべて通過。
- このPC（Windows）では `tools/netgd-recv`・`tools/netgd-menu` の C のテストが、マージ前の main でも同じように失敗する（recv は 52 件中 43 件、menu は 11 件のエラー。`job.ngj missing`・一時ファイルの作成失敗など、Windows の環境によるもの）。CI（Linux）で確認する。マージで増えた失敗はない（recv の追加テスト 1 件は同じ理由で失敗）。
- `fix/raw-audio`（e2cad6af）は R144 の純正の結果（音声で 0x20・0x10 は 2,352 B）と逆なので取り込まない。ブランチと作業フォルダの削除はユーザーの確認待ち。
- 信頼度：ビルド・ホストテストは確認済み。実機は未確認。
- 関連：R139、R141〜R145。

### R147 CHECK のあとの CDB フェーズの DRDY（R144 a の訂正）（Sonnet 調査・Fable レビュー・Opus 確認）

- **訂正：R144 a の読みは誤り**。純正の CDB フェーズの DRDY は「ディスクがあるか」ではなく、**直前のコマンドの最終 status の DRDY** に従う（成功 0x50 → 次の CDB フェーズは 0x58、CHECK 0x11 → 0x18）。
  記録の各行の `cdbst=` はそのコマンド自身の CDB フェーズで、前のコマンドの結果を表す。R144 が「ディスクがある CHECK のあとは 0x58」としたのは CDREAD_FLAGS の行で、`tools/gdprobe/probes.c` が CHECK のたびに隠れた REQ_ERROR（成功 0x50）を送るため、次の行は 0x50 のあとだった。
- 確認：隠れたコマンドのない隣り合う行の組を数えると、記録 13 は 0x50 → 0x58 が 67 組・0x11 → 0x18 が 23 組、記録 14 は 27 組・3 組で、例外 0（ディスクあり・なし・窓の中とも）。
- **NetGD の main はすでに純正と同じ**：FPGA は MCU が最後に書いた status の DRDY を保ち、PACKET でも変えない（`fpga/amaranth/hw/ide_device.py` の `drdy`）。ただし NetGD の実機では `cdbst` を測っていない（コードを読んだ結論）。
- ブランチ `exp/drdy`（`449fd690` FPGA・`20e83a4b` ファーム、Sonnet）は誤った前提で作られ、取り込むとディスクありの CHECK のあとが 0x58、ディスクなしの成功のあとが 0x18 になって純正から離れる（Fable のレビュー）。**取り込まない**。削除はユーザーの確認待ち。
- 調べて分かったこと（参考）：MCU が PACKET を知るのは約 100 µs 後で、CDB フェーズの status をファームから合わせることはできない。
- 信頼度：純正の規則は確認済み（実機の記録）。NetGD 側はコードから。gdprobe で NetGD の `cdbst` を記録 13 と比べれば確定する。
- 関連：R144、`docs/research/probe-records/stock_20261122_13_r137-abg.txt`。

### R148 R144 の純正の規則を NetGD に入れた（種別検査・音声トラック・ディスク形式・切替中の SECNR をトラックのモードで）（Opus）

- 担当：Opus（サブエージェントが実装）。ブランチ `feat/stock-rules`、コミット `b664e29b`（R146 のマージの先端から）。未取り込み。
- トラックにモード（音声・Mode 1・Mode 2）を持たせた：CDI は DiscJuggler のトラックモード（記述子の +16）、GDI のデータは Mode 1（2,336 B は Mode 2）。ファームはセッション番号のバイトの bit 7 に入れ、`Track` は 32 B のまま（別のバイトにすると bss +392 B）。
- CD_READ の種別検査はトラックのモードで判定（`cd_read_type_mismatch(flags, mode)`）：Mode 1 は 0x28、Mode 2 は 0x24、音声は 0x24・0x28 を 5/64/00。0x20・0x10 は常に読める。
- 音声トラックは 0x20・0x10 で 2,352 B の PCM をそのまま返す（複数セクタも）。従来は 2,048 B（PCM の +16 から）だった。2,352 B の経路を `raw-sectors` の外に出し、この機能はデータトラックの 0x10 だけを足すものにした。
- ディスク形式：GDI 0x80、CDI は Mode 2 があれば 0x20、Mode 1 だけなら 0x10（純正の `01 1f ...`、SECNR 0x11）、音声だけなら 0x00（未測定、Flycast と同じ）。
- 切替中の SECNR：0x06 → 0x00 は上位ニブル 0、窓のあとに 0xX1（空フォルダは 0x07）。従来は窓の中もディスク形式を出し（CDI で 0x26 など）、空フォルダは 0x87 だった。窓の中とイメージなしの `disc_format()` は 0。
- テスト：`common/discimg` 149 件（6 件追加）、`test_expect.py` 13 件（1 件スキップ）。expect の予測と記録 13・14 の差は GDEMU_VERSION（D15）だけ。
- 大きさ：2E `release-z` の `resident,sd-fast` は +12 B（118,188 B、上限 122,368 B まで残り 4,180 B）、bss は変わらず。
- 実機での注意：音声トラックの CD_READ は既定のビルドでも 2,352 B の経路を通る（実機未確認。奇数セクタの DMA は 32 B の倍数にならない）。イメージなしで起動したときの SECNR は 0x82 → 0x02。記述子にモードが無い CDI の扱いは推測。
- 信頼度：ホストのテストと予測は確認済み。実機では未確認。
- レビュー（Fable）への対応（コミット `f0dccd36`、親 `b664e29b`）：
  - 起動時と DEVICE RESET で、イメージが無い（`media_present` が偽）ときの SECNR を `0x07`（NO DISC、形式 0）にした（`rest_secnr`）。窓の中の DEVICE RESET・バスリセットは窓の値（`window_secnr`）を書く。
  - 切替の窓の SECNR を時間で進めるようにした：`ide_task` の待ちを「PIOA の信号か、次の段階の境目のタイマー」にし、タイマーでは SECNR だけを書き直す（`0x06` → open_time で `0x00` → 合計で `0xX1`／`0x07`）。窓を閉じることと UA は従来どおり次のコマンドで。
  - CDI の記述子のモードが 1・2 なら、control が音声でもそのモードのデータとする（Flycast と同じ）。control の値は TOC のためにそのまま残す。
  - 2,352 B で格納されていない音声トラックの CD_READ は ILLEGAL REQUEST（`cd_read_unservable`）。
  - `Track` の ctrl（下位 4 ビット）とモード（ビット 4〜5）を 1 バイトに詰めた（`discimg::pack_ctrl_mode`、ホストテストあり）。32 B であることをコンパイル時に確認。
  - テスト：`common/discimg` 151 件、`test_expect.py` 13 件（1 件スキップ）。2E `release-z` の `resident,sd-fast` は 118,684 B（`b664e29b` から +508 B、上限 122,368 B まで残り 3,684 B）、bss は −4 B。
- 関連：R126、R130、R134、R141、R144。

### R149 C のツールのテストが Windows で通らなかった原因（R146 の訂正）（Fable）

- 担当：Fable（サブエージェント）。ブランチ `fix/ctests-windows`、コミット `b54c43f0`。未取り込み。
- 原因：このPCで最初に見つかる `python` は DreamSDK の MSYS 版（`C:\DreamSDK\usr\bin\python.exe`、`sys.platform=cygwin`）。テストは `os.name` で `.exe` の有無を決め、`tempfile` の POSIX パス（`/tmp/...`）を渡すので、MSYS が `/` で始まる引数を書き換えて、ネイティブの gcc（scoop の mingw-w64）で作ったテストが別の場所を見る（例：`/02/DISC.GDI` → `C:/DreamSDK/02/DISC.GDI`）。C のコードとテストの不具合ではない。
- 確認：ネイティブの Python（`py -3`）なら、変更なしの main で netgd-recv 53 件・netgd-menu 77 件がすべて通過（メインでも recv を再確認、exit 0）。
- R146 の「Windows の環境で失敗する」は、この原因だった。
- 修正：両方の `run_tests.py` の先頭に、MSYS / Cygwin の Python とネイティブの gcc の組み合わせなら「`py -3` で実行して」と言って止まる確認を入れた（Linux とネイティブの Python は素通り）。README の `python …` はそのまま。
- 信頼度：確認済み（このPC）。Linux での無害さは CI で確認する。
- 関連：R146。

### R150 バスリセットのあとの SECNR と、SECNR の読み→書きの隙間（R148 のレビューへの対応）（Opus）

- 担当：Opus（サブエージェント）。ブランチ `fix/secnr-reset`、コミット `237130e6`（親は main `6ef6dc87`）。未取り込み。指摘は比較のセッションのレビュー。
- バスリセット（SRST・RSTn）のあと、窓の外でディスクが無いと SECNR が 0x01（EJECT のあとは旧形式|1）になっていた。純正どおり 0x07 にした（`discimg::atapi::reset_secnr`、`reassert_disc_format` と `cancel_swap_window` の両方）。
- ディスクがあるときは従来どおり、形式と FPGA が戻した状態ニブル 1 のまま。`rest_secnr` を使うと初回切替前が待機 0x_2 になるが、純正の記録が無いので使わない。
- FPGA のスロット 6 は MCU の書き込みで lba_low と lba_mid を同時に書く（バイトレーン無し、`ide_device.py` 1121〜1131 行）。lba_mid はホストが BYCTLLO を書く場所なので、`set_secnr` の読み→書きの間にホストが書くと値が消える（窓のタイマーと CDDA 終了の経路。コマンド処理中はホストが BSY を待つので起きない）。
- ファームでは読み→書きを割り込み禁止にして隙間を縮め、タイマーは値が同じなら書かない。完全に直すには FPGA でスロット 6 を下位バイトだけ書けるようにする（スロット 5 と同じ）。次のビットストリームの候補。
- テスト：`common/discimg` 152 件（1 件追加）、4 種類のビルドが成功、2E release-z は +8 B。実機は未確認。
- 関連：R126、R148。

### R151 D14：Form 2 のセクタを 2,324 B で返す（feature `form2-sectors`）（比較のセッション）

- ブランチ `feat/form2-sectors`、コミット `b7b3b578`（main `6ef6dc87` に付け直し済み）。既定はオフ。
- CDI の 2,336 B 格納の Mode 2 トラックで、読むセクタがすべて Form 2（サブモードのビット 5）のとき、`0x20` で 2,324 B／セクタ（[8:2332]）を返す。Form 1 と混ざる読み、`0x28`、5 セクタを超える読み、写像の無いトラックは 2,048 B のまま。サブヘッダは SD の 1 回の読みで確かめ、Form 2 でなければ通常の 2,048 B のキャッシュに使う。
- 予測と記録 05（イメージ 4・5）の差は 8 → 4 件（SEEK_01 の 2,324 B と crc が一致）。大きさは既定で 2E release-z +20 B、機能ありで +532 B。テストは先に書いて失敗を確認。実機は未確認。

### R152 純正の記録と予測の全面比較・容量の内訳・予測の cdbst / secnr（比較のセッション）

- ブランチ `docs/stock-audit`（`52910f65`、`docs/research/stock-diff-audit.md`）、`feat/expect-cdbst-secnr`（`f4498c46`、`docs/stock-audit` から）。
- 比べられる記録 13 本の差は、既定で 102 件、`--raw-sectors --form2-sectors` で 75 件。残りは D15（GDEMU_VERSION、27 行、承知の上）と D11（純正がマウントしない形の GDI、48 行。今の動きのままにする）。予測の誤りは無し。
- 予測が `cdbst=`（直前が CHECK なら 0x18、そうでなければ 0x58。gdprobe が記録しない CHECK のあとの REQ_ERROR と切替のポーリングも数える）と `secnr=` を出すようにした。記録 13・14 ですべて一致。
- 容量（2E release-z の `resident,sd-fast`）：c8d2cb02 から +1,016 B で、上限まで残り 3,664 B。大きいのは `handle_packet` 8,956 B・`main_task` 4,332 B・`sweep` 4,236 B・`load_image` 3,764 B・embedded_sdmmc 計 6.6 KB。削る案は A（めったに使わないコマンドを分ける）・B（`sweep` の展開）・C（名前をバイトで扱う）・D（embedded_sdmmc の置き換え）。LZMA の辞書を大きくしても −99〜−554 B だけ。

### R153 名前と INI の読み取りをバイトで扱う（R152 の案 C）（比較のセッション実装、Fable レビュー）

- ブランチ `perf/name-bytes`、コミット `e5732b62`（main `6ef6dc87` から）。`common/gamecfg`・`common/fatmap`（lfn.rs）・`mcu/netgd/src/gdi.rs` を `&str` からバイト列に。2E の像から `core::str`・`core::char` が消えた。
- 大きさ（text）：4E −2,428 B、2E −3,380 B、2E release-z の `resident,sd-fast` −2,556 B（115,968 B、上限まで残り 6,240 B）、v60 −3,384 B。
- テスト：gamecfg 37・fatmap 52・discimg 151 件。旧（`&str`）と新の結果を約 40 万の生成入力（CRLF・タブ・VT/FF・BOM・Shift-JIS・不正な UTF-8・長すぎる値）で比べるテストを追加。
- Fable のレビュー：挙動の違い・新しい panic の経路は無し。`widened_eq` は 300 万組で旧と一致（使い捨てのテスト）。指摘は小さなものだけ（`widened_eq`・`mounted_number` のホストテストが無い、`fit` の unsafe の前提、gdi.rs の `trim_ascii` が VT を空白として扱わない（main と同じ））。実機は未確認。

### R154 gdprobe：切替中のレジスタのポーリング・窓の中の DEVICE RESET・音声だけの CDI（R148 の確認用）（Opus）

- ブランチ `feat/gdprobe-r148`、コミット `d615fa63`。記録の形式は 2。
- `swap_regpoll`：`52 82 n` のあと 1,000 ms はパケットを送らず、ALTSTATUS・ERROR・割り込み理由・SECNR を 2 ms ごとに読み、変化を `SW_REGPOLL` で記録（STATUS は読まないので割り込みは消さない）。
- `swap_devreset`：同じイメージにもう一度切り替え、50 ms・200 ms 後に ATA DEVICE RESET（0x08）を送り、署名レジスタと SECNR を `R<ms>_SW_DEVRESET` で記録。ATA のホワイトリストを新設（0x08 と 0xA1 だけ）。
- mksdcard のイメージ 11：音声トラック 2 本だけの CDI（データトラック無し）。データトラックが無いときは `NO_DATA_TRACK` を記録して IP_READ・速度・シークを飛ばす。
- テスト：gdprobe 57,668 件、compare 27 件、mksdcard 23 件。カードの中身は `H:\NetGD_probe_sd_v4`（`11/disc.cdi` MD5 `34f49644…`）。実機の実行はこれから。

### R155 純正の切替中のレジスタ（コマンドなし）・窓の中の DEVICE RESET・音声だけの CDI（R154 の実機実行）（Opus）

- 担当：Opus。gdprobe は `feat/gdprobe-r148`（`d615fa63`）。試験用 SD に `11`（音声だけの CDI）を追加し MD5 で照合。GDEMU.ini は元の内容（150 / 150 / 1）。
- 記録：`docs/research/probe-records/stock_20261122_15_regpoll-devreset.txt`（`images=4,3,11,7`、`return_to=2`、`abort=0`）。`compare.py --manifest` は 547 件一致・不一致 0（イメージ 11 の 2 件も一致）。
- 結論：
  - **コマンドを送らなくても SECNR は時間で進む**：`52 82 n` の約 3 ms 後に `0x06`、150 ms で `0x00`、300 ms で形式|1（CDI 04 = 0x21、GDI 03 = 0x81、音声だけの CDI 11 = 0x11）、空フォルダ 07 は `0x07`。**NetGD の `f0dccd36`（窓のタイマーで SECNR を書き直す）は純正と同じ**。ALTSTATUS はこの間 0x50 のまま。
  - **窓の中の DEVICE RESET（0x08）**【R157 で訂正：同じフォルダへの再切替のあとで、窓は見えていなかった】：50 ms・200 ms のどちらでも、BSY のあと ALTSTATUS `0x00`・ERROR `0x01`・割り込み理由 `0x01`・署名 `14 EB`、SECNR は**すぐに `0x00`**、そして**リセットから約 150 ms 後に最終の値**（0x21 / 0x81 / 0x11 / 0x07）。最初の `0x06` には戻らない。ALTSTATUS は次のコマンドまで `0x00`（DRDY = 0）。そのあとの TUR の流れ・UA・REQ_STAT は通常と同じ。
    **NetGD（R148 の `f0dccd36`）は窓の中の DEVICE RESET で窓の値（open 中なら `0x06`）を書くだけで、純正と違う**。純正は「DEVICE RESET で検出の段階（150 ms、`detect_time` と同じ値なので区別はまだ）をやり直す」ように見える。
  - **音声だけの CDI のディスク形式は 1（CD-ROM）**：SECNR `0x11`、REQ_STAT `01 1f 01 01 01 00 00 96`。**NetGD（R148）の推測 0（Flycast）は違う**。TOC は音声 2 本、REQ_SES(2) は CHECK。音声の CD_READ は R148 の規則どおり（0x20・0x10 は 2,352 B、0x24・0x28 は 5/64/00）。
- 対応：音声だけの CDI のディスク形式を 1 にする。窓の中の DEVICE RESET は SECNR `0x00` にして、リセットから検出の段階をやり直す。DEVICE RESET のあとの ALTSTATUS（0x00）を NetGD でも確かめる。
- 信頼度：確認済み（実機）。
- 関連：R126、R144、R148、R154。

### R156 R155 の対応（音声だけの CDI = 1、窓の中の DEVICE RESET）と、記録 15 で見つかった新しい差（Opus）

- 担当：Opus（サブエージェントが実装）。ブランチ `fix/r155-stock`、コミット `1bc2080a`（main `34b57a74` から）。未取り込み。Fable のレビュー中（2026-11-22 時点で結果待ち）。
- 音声だけの CDI のディスク形式を 1（CD-ROM、SECNR 0x11）に。規則は GDI 0x80・Mode 2 があれば 0x20・それ以外の CDI は 0x10（`discimg::atapi::disc_format`）。
- 窓の中の DEVICE RESET は、リセットの時刻から窓を検出の段階でやり直す（`swap_window_after_device_reset`、長さは detect_time。純正の 150 ms は open_time とも同じ値なので未区別）。SECNR はすぐ 0x00、detect_time 後に最終の値。完了は ALTSTATUS 0x00・ERROR 0x01（従来 0x50・0x00）。窓の外は変えていない。
- 予測に `--regpoll`・`--devreset`・NO_DATA_TRACK を追加。記録 15 との差は REGPOLL 以外は D10・D14・D15 だけ。SW_DEVRESET と、そのあとの REQ_STAT・REQ_ERROR はすべて一致。
- **新しい差（未対応）**：
  - 純正は成功したコマンドのあとも ERROR レジスタに前の sense key（0x50 など）を残す（NetGD は 0x00）。gdprobe のコマンドごとの行では err=0x00 と出るので、レジスタのポーリングでだけ見える。
  - 同じイメージへの再切替（R50・R200 の回）では、純正の SECNR は 0x06・0x00 を出さず前の値のまま（UA は来る）。NetGD はマウントのたびに窓を開く。純正の DEVICE RESET が窓に関係なく検出をやり直す可能性もある（データ無し）。
- 次の実機の回の準備：`H:\OpenGDEmu-probe4\tools\gdprobe\host\gdprobe.cfg` を seq 16（`images=4,3,7`、`swap_devreset_ms=600,2000`）にした。窓の外での同じイメージへの再切替（リセットまでの 600 ms・2,000 ms に窓を開くか）と、窓の外の DEVICE RESET と、ERROR レジスタを確かめる。
- テスト：discimg 155 件、test_expect 15 件（1 件スキップ）、4 種類のビルドが成功。2E release-z はコード +56 B（パディングの境目を越えて像は +504 B、上限まで残り 5,888 B）。実機は未確認。
- 関連：R148、R150、R155。

### R157 R155・R156 の訂正：記録 15 の DEVICE RESET は「窓の中」ではなかった（Fable レビュー）

- **訂正**：記録 15 の DEVICE RESET の 8 回は、どれも**いまマウントしているフォルダへの再切替**のあとで、純正の SECNR はリセットまで前の値のまま（`0x06`・`0x00` が一度も出ない。例：記録の 361〜363 行、R200 のイメージ 4 は 200 ms・99 サンプルで変化なし）。つまり純正は同じフォルダへの再切替で窓を開かない（か、SECNR に出さない）。**R155 の「窓の中の DEVICE RESET」という読みは誤り**で、測ったのは「窓の見えない DEVICE RESET」：SECNR はすぐ `0x00`、ALTSTATUS `0x00`・ERROR `0x01`、約 150 ms 後に最終の値、そのあと UA。
- ありそうな純正の規則は「DEVICE RESET はいつでも検出をやり直す（約 150 ms）」。BIOS のリセットや KOS の `gdrom_init` のように窓の外で使われる場面が多い。seq 16（600 ms・2,000 ms でのリセット）で確かめる。150 ms が detect_time かどうかも未確定。
- `fix/r155-stock`（`1bc2080a`）への判断：**音声だけの CDI = 1（`disc_format`）は正しい**（記録の SECNR 0x11）。**DEVICE RESET の部分（窓の中だけ検出をやり直す）は前提が違うので、seq 16 のあとまで取り込まない**。
- ほかの指摘：
  - ERROR 0x01 は今の FPGA では出せない（エラーレジスタはビット 2 と 4〜7 だけ、`ide_device.py` 721・1096〜1098 行）。予測（`expect.rs` 883 行）は 0x01 と書くので純正と「一致」に見えるが、実機の NetGD は 0x00。予測を 0x00 にするか、次のビットストリームでビット 0 を足す。R156 の「SW_DEVRESET はすべて一致」は予測の上だけの話。
  - DEVICE RESET のあとの status 0x00（DRDY = 0）は FPGA 上は問題なし（次の PACKET の CDB フェーズは 0x08 で受け付ける）。
  - 窓の中で繰り返しリセットすると、そのたびに detect_time だけ延びる（純正は不明）。
  - 同じフォルダへの再切替で NetGD は窓を開く（`mounted()`）が、純正は開かない。これも seq 16 で確かめる。
- 信頼度：記録の読み直しは確認済み。純正の規則は推測（seq 16 待ち）。
- 関連：R155、R156。

### R158 この PC で Supra の環境を作り、AG16K のビルドを再現した（Opus）

- 担当：Opus（メインセッション）。ユーザーが WSL と Ubuntu 24.04.5 を入れた（PC の再起動で仮想マシン プラットフォームが有効に）。
- Supra 2026.03.b0 の Linux 版を Internet Archive（`agm-micro/FPGA/2026.03/Supra-2026.03.b0-a052d0a8-all.tar.gz`、187,369,986 B、MD5 `6bf833a5…` はアーカイブの記録・R99 と一致）から `H:\Supra\` に取得し、WSL の `~/supra-linux/x/Supra-2026.03.b0` に展開。`bin/af`・`map/bin/yosys` の SHA-256 は `ag16k-supra-build.md` §1 と一致。
- WSL に最初からあるもので足りた（`unshare`・`timeout`・`sha256sum`・`python3`・`xz`）。`unshare -rn` の中は `lo` だけ。メモリは約 3 GB なので、Supra は同時に 1 つだけ（エージェントには `flock ~/supra.lock` を使わせる）。
- `fpga/agm/build.sh --work ~/agm-build`（仮ピン）の結果：ロジック 2,368 / 16,624（14 %）、LUT 2,035、FF 1,103、M9K 14、PLL 1、ピン 66。Fmax は 48 MHz 系 92.6 MHz、11.2896 MHz 系 159.4 MHz、`DC_DATA` の余裕 +3.4 ns。`.rbf` 552,352 B（SHA-256 `e7d514af…`）、LZMA 39,178 B。R106 の再現（資源 2,027 / 1,103、LZMA 39,857 B）とほぼ同じ（コアは R106 以降の変更を含む）。
- 仮ピンのビットストリームなので基板には流さない（`output/` は gitignore）。
- 次：ピン探し（`fpga/pinfind`）の初めての Supra ビルドと R145 の未解決点、FPGA のスロット 6 の下位バイト書き込み（R150）とエラーレジスタのビット 0（R157）をエージェントに割り当てた。
- 信頼度：確認済み（このPC）。
- 関連：R92〜R95、R99、R106。

### R159 純正の同じフォルダへの再切替と、窓の外の DEVICE RESET（seq 16、R157 の確認）（Opus）

- 担当：Opus。gdprobe は `feat/gdprobe-r148`（`d615fa63`）、設定は `images=4,3,7`・`swap_devreset_ms=600,2000`。記録：`docs/research/probe-records/stock_20261122_16_reswitch-devreset.txt`（208 行、`abort=0`）。GDEMU.ini は元の内容（150 / 150 / 1）。
- 結論：
  - **同じフォルダへの再切替（`52 82 n` で今の n）では、純正は窓を開かない**：600 ms・2,000 ms のあいだ SECNR は前の値（0x21 / 0x81 / 0x07）のまま、ALTSTATUS も 0x50 のまま。**NetGD は再切替でも窓を開く（`mounted()`）ので違う**。
  - **DEVICE RESET（0x08）は窓に関係なく同じ**：SECNR はすぐ `0x00`、ALTSTATUS `0x00`・ERROR `0x01`・割り込み理由 `0x01`・署名 `14 EB`、**リセットから約 150 ms 後に最終の値**（601 → 752 ms、2,000 → 2,149 ms など）。最初の `0x06` は出ない。記録 15（50・200 ms）とも同じ。→ **純正の規則は「DEVICE RESET はいつでも検出（約 150 ms）をやり直す」**。150 ms が detect_time か固定値かは未区別（INI の detect_time を変えて確かめる）。
  - リセットのあとの最初の TUR は 6/28/00（UA）、次は READY。空フォルダは 2/3A/00。ただしリセットの前に同じフォルダへの再切替をしていて、その間にコマンドを送っていないので、**UA が再切替から来たのかリセットから来たのかは区別できない**（再切替だけ・リセットだけの回が要る）。
  - ERROR レジスタは成功のあとも前の sense key（0x50・0x60・0x20）を残す（R156 と同じ）。
- 対応（NetGD）：
  1. 同じフォルダへの再切替では窓を開かない（UA を出すかは次の回で確かめる）。
  2. DEVICE RESET は窓の有無に関係なく、SECNR `0x00`・status `0x00`・ERROR `0x01`（FPGA のビット 0、`feat/fpga-regs`）・約 150 ms 後に最終の値。
  3. 次の実機の回：同じフォルダへの再切替だけ（リセットなし）・切替なしの DEVICE RESET だけ・INI の detect_time を変えた回。
- 信頼度：確認済み（実機）。
- 関連：R155、R156、R157。

### R160 純正の「同じフォルダへの再切替だけ」と「DEVICE RESET だけ」（seq 17、R159 の 3 の答え）（Opus）

- 担当：Opus。gdprobe は `feat/gdprobe-seq17`（`6c548f3b`、新しい設定 `swap_reswitch`・`devreset_only`）。記録：`docs/research/probe-records/stock_20261122_17_reswitch-only-devreset-only.txt`（`images=4,3,7`、`abort=0`）。GDEMU.ini は元の内容（150 / 150 / 1）。
- 結論：
  - **同じフォルダへの再切替だけ（リセットなし）は、実質なにもしない**：窓なし、SECNR・ALTSTATUS は 1,000 ms 変わらず、次の TUR はすぐ READY で **UA なし**（`ua_28=0`）。REQ_STAT も前の状態・位置のまま（例：`01 2f 41 02 01 00 2e 4c`）。
  - **DEVICE RESET だけ（500 ms 待ってから、切替なし）**：SECNR はすぐ `0x00`、ALTSTATUS `0x00`・ERROR `0x01`、約 150 ms 後に最終の値、次の TUR は **6/28/00（UA）**、その次は READY（空フォルダは 2/3A/00、UA なし）。**REQ_STAT はトラック 1・FAD 150 に戻る**（`01 2f 01 01 01 00 00 96`）＝ DEVICE RESET は再生・ヘッドの位置も新しくマウントしたときと同じに戻す。
  - → 記録 15・16 の UA は DEVICE RESET から来ていた。
- 対応（NetGD、`fix/r159-devreset` の担当に伝えた）：同じフォルダへの再切替は何もしない（窓・UA なし）。DEVICE RESET は SECNR 0x00・status 0x00（次のコマンドまで）・ERROR 0x01・約 150 ms 後に最終の値・UA・ヘッドの位置をトラック 1 / FAD 150 に戻す。
- 残り：150 ms が detect_time か（seq 18、GDEMU.ini の `detect_time = 400`）。
- 信頼度：確認済み（実機）。
- 関連：R155〜R159。

### R161 DEVICE RESET のあとの検出の時間は detect_time（seq 18、GDEMU.ini の detect_time = 400）（Opus）

- 担当：Opus。gdprobe は `feat/gdprobe-seq17`（設定 `gdprobe.cfg.seq18.example`）。試験の前に SD の GDEMU.ini を `detect_time = 400` に変えた（`open_time = 150`・`reset_goto = 1` はそのまま。元の内容は `H:\NetGD_probe_sd\GDEMU.ini.before_seq18`、試験のあと戻す）。記録：`docs/research/probe-records/stock_20261122_18_detect400.txt`（`abort=0`）。
- 結論：
  - 通常の切替：`0x06` → 150 ms（open_time）で `0x00` → 約 550 ms（open_time + detect_time）で最終の値。R135 の「窓 = open_time + detect_time」と同じ。
  - **DEVICE RESET のあと SECNR が最終の値になるまでは約 400 ms ＝ detect_time**（detect_time = 150 のときは約 150 ms、R159・R160）。DEVICE RESET は「open を飛ばして検出（detect_time）からやり直す」。UA・ヘッドの位置の戻り・空フォルダの 2/3A/00 は R160 と同じ。
  - 同じフォルダへの再切替だけは今回も何もしない（UA なし）。
- 対応：`fix/r159-devreset` の担当に「検出の長さは detect_time」と伝えた。
- 信頼度：確認済み（実機）。
- 関連：R135、R159、R160。

### R162 ピン探しが Supra で初めて最後まで通った（R145 の未解決点）（Opus）

- 担当：Opus（サブエージェント）。ブランチ `feat/pinfind-supra`、コミット `01279ace`（main `5a5252d3` から）。未取り込み。基板には何も流していない。
- Supra 2026.03.b0（WSL）でピン探しの `build.sh` が初めて最後まで通った（osc 既定・ring・段階 0）。`.rbf` 552,352 B、LZMA は osc 14,160 B・ring 14,320 B・段階 0 1,699 B、ピン 169 / 251。ビルドは 2〜4 分。
- `cycloneive_clkctrl` は af_map が知らず（`NO_ALTA_GCLKSW` のときだけの blackbox）、`alta_gclksw` は af_run が「no corresponding resource」のあと落ちる。`--clkctrl` を既定オフにした（af_run が自分で GCLK を作る）。
- 実際の配置は `alta_db/io.asf`（af_run が書く I/O 配置のデータベース）から読める。`P[5]` の割り当てを外す実験で `placed at pin DDR_DM1` と出て io.asf にも DDR_DM1 が出たので、要求の写しではなく Supra の結果と判断した。`checkpnr.py` が既定で読む（`--placement` は不要）。
- 配置配線後のネットリストにはボール名が無く座標（coord_x/y/z）だけなので、ポートごとに座標が 1 つで重複しないことを確かめ、`.sites` に残す。`--sites-ref` で osc・ring・段階 0 と本番 NetGD の 66 本が同じ座標に一致した。
- hold（G1・G2・C1・D2・特別な機能・DDR の F10/M10/L11/M11・クロックボール）の割り当ても Supra は受け付け、hold のパッドは `.oe(gnd)`。pinmap のユーザー I/O になりうるボールで設計に無いものは 0 本。`alta_osc` とリング 31 段も配置配線を通った（推定 Fmax 70〜76 MHz、実周波数は不明）。
- `--gate-sim` は WSL に Icarus Verilog が無いので未実施（入れるにはユーザーの許可が要る）。ファームは実ビットストリーム入りでフラッシュ 32,436 B（osc の段階 1・2。最初の実機の段階 0 用には作り直しが要る）。
- 残り：io.asf と実際のシリコンの一致はロジアナでしか確かめられない、alta_osc の周波数（T ≥ 20 µs は 51 MHz 以下のときだけ）、`early_done` の方針、README §0 の人の作業（基板の外での給電の練習、ロックされていない純正ファームのバックアップ、PS ピン・MSEL1・LED の導通）。
- 関連：R142、R143、R145、R158。

### R163 NetGD に純正の DEVICE RESET と同じフォルダへの再切替を入れた（R159〜R161）・FPGA のスロット 32 / err_lo（Opus・Sonnet）

- `feat/fpga-regs`（Sonnet、`db23bad6`・`dcc499a1`、未取り込み）：新しい MCU のスロット 32（lba_low = SECNR だけを書く。読むと上位バイトが 0xA5）で R150 の読み→書きの隙間を解消。ファームは起動後に一度だけ調べる（スロット 12 = 0xC0DE・スロット 32 の上位 0xA5・下位がスロット 6 と同じ、さらに書いて読み戻して一致したときだけ使う。結果は info! で 1 回記録）。古いビットストリームでは従来の読み→書き。ERROR のビット 0・1（`err_lo`）を保持してホストに見せる（PACKET の書き込みとリセットで消える）。シミュレーション（test.py 43・test_top.py 6 ほか）と AG16K の Supra ビルド（ロジック 14 %、48 MHz 系 Fmax 92 MHz、余裕 +3.2 ns）が通過。Fable のレビュー：古いビットストリームの未使用スロットは 0 を返し、7 ビットの番地は全部デコードされるのでスロット 0 に化けない。ただし A6 を初めて使うので、基板で A6 が切れているとスロット 32 がスロット 0 に化ける → 上の厳しい確認を追加。Cyclone II（v5.5）のビットストリームは Quartus が無いので作り直せない。
- `fix/audio-cdi-format`（Sonnet、`755a6658`、未取り込み）：`fix/r155-stock` の正しい部分だけ（音声だけの CDI = 0x10）。予測の `--devreset` は NetGD が実際に出す値を書く。
- `fix/r159-devreset`（Opus、`539627c8`、`fix/audio-cdi-format` に `feat/fpga-regs` を取り込み、未取り込み）：
  - DEVICE RESET は窓の有無に関係なく「再検出」（`WindowKind::Redetect`）：SECNR はすぐ 0x00、detect_time 後に最終の値、status 0x00・ERROR 0x01・IRR 1 は次のコマンドまで、そのあと媒体があれば UA、CD-DA を止めてヘッドを戻す。書き込みセッション中はしない。
  - 同じフォルダへの再切替（`52 82 n`・`52 81`）は何もしない。
  - 予測に `--reswitch`・`--devreset-only`・`--old-bitstream` を追加。記録 15〜18 の DEVICE RESET・RS_・DR_ の行はすべて一致。
  - 残りの差：ERROR に前の sense key が残る（純正）、ブートローダーの版、D10・D14、空フォルダの最初のサンプル、**読み込みのあとのヘッドの位置（純正は CD_READ の位置を REQ_STAT に返す、新しい差）**。
  - 2E release-z は +492 B（116,640 B）。Fable のレビュー中。
  - 実機で確かめること：起動時のリセット（BIOS・KOS）のあと detect_time だけ NOT READY と UA が出ても起動できるか。再検出中のコマンドへの応答（NetGD は 2/04/01）は純正で未測定。
- 関連：R150、R155〜R162。

### R164 純正の再検出中のコマンドへの応答（seq 20）・GDEMU.ini を戻したあとの確認（seq 19）・g2bench の最初の実行（Opus）

- seq 19（`feat/gdprobe-seq17` の設定のまま、GDEMU.ini を 150 / 150 / 1 に戻したあと）：切替は 150 ms・300 ms、DEVICE RESET のあとは約 150 ms で最終の値。元に戻ったことを確認（記録はコミットしない）。
- seq 20（`feat/gdprobe-seq20`、`addeb4f6`、`devreset_cmd=on`・10 / 50 / 100 ms）。記録：`docs/research/probe-records/stock_20261122_20_cmd-during-redetect.txt`（`abort=0`）。
  - **DEVICE RESET の再検出中のコマンドには、純正も NOT READY 2/04/01** を返す（TUR・REQ_STAT とも CHECK、REQ_ERROR は `f0 00 02 … 04 01`）。SECNR は 0x00 のまま。コマンドのあとの ALTSTATUS は 0x50（コマンドが status を書き直すので、0x00 は次のコマンドまで）。
  - detect_time（150 ms）が過ぎると、次の TUR が 6/28/00（UA）、その次が READY（リセットから約 170〜180 ms）。空フォルダは 2/3A/00 のまま READY にならない。
  - **NetGD の `fix/r159-devreset` は同じ**（再検出中は 2/04/01）。BIOS・KOS の起動時のリセットで NetGD だけが違う答えをする心配は、このコマンドの面では無くなった（起動の実機試験はまだ）。
- g2bench（`feat/g2bench`、`dce4d753`、Dreamcast + BBA だけで `/pc/` の読み込みを測る）の最初の実行：4 KiB の fread が **38 KB/s**（1 回約 105 ms、最大 165 ms）。16 KiB で dc-tool-ip が `error: 10055`（WSAENOBUFS）で終了し、以降は測れなかった。原因の調査（`12bc191a`）：dcload の read は 1 回ごとに LOADBIN・PARTBIN（1440 B、10 個ごとに 1.8 ms 休み）・`-f` なしなら 25 ms の待ち・DONEBIN・RETVAL の往復 3 回で、大きさに関係ない固定費が大きい（残り約 80 ms は不明）。10055 は dc-tool-ip の `send_cmd` が WSAENOBUFS を致命的とみなすため。g2bench は CPU の測定を先に、読み込みを 1・4・16・64 KiB の順に各 30 秒、結果を毎回書くように直した。次は通常と `-Fast` で比べる。
- 関連：R159〜R163、`docs/research/g2-perf-plan.md`（`docs/g2-perf-plan`）。

### R165 自前の FAT 読み込み（ホストだけ）と、embedded_sdmmc 0.9.0 の panic（比較のセッション）

- ブランチ `feat/fatrd-host`（`707d2bf8`・`34f7fac0`・`e70ae2b2`、main `e4995981` から）。`common/fatmap` だけ、feature `reader`（既定オフ）。ファームの像はバイト単位で変わらない。未取り込み。
- 段階 0（差分テスト）：embedded-sdmmc 0.9.0（ファームと同じ版）を dev-dependency にし、bootcore の 34 個の試料と純 Rust の FAT32/16 イメージ生成器で比べる（`tests/oracle.rs` 13 件）。段階 2：no_std・alloc なしの `vol`・`dir`・`sfn`（`tests/reader.rs` 21 件）。fatmap 86 件が `fat16` あり・なしで通過。
- embedded_sdmmc との違い（テストで固定、自前の方が正しいと判断）：一覧にボリュームラベルを出さない、248〜255 文字の名前を保つ、削除・壊れた断片で長い名前の連なりを切る（Windows と同じ）、バッファに入らない名前は「長い名前なし」、小さな FAT32（65,525 クラスタ未満）とスーパーフロッピーをマウントできる、先頭の孤立した上位サロゲートは U+FFFD。
- **頑健性の問題**：embedded_sdmmc 0.9.0 は、13 文字いっぱいの断片のあとに孤立した UTF-16 サロゲートで始まる断片が続く長い名前で **panic する**（"Vec was full?!"、`tests/reader.rs` の `surrogates_match_sdmmc` の 6・8 で再現）。**細工したフォルダ名・ファイル名のカードで、今のファームはディレクトリの一覧や名前の探索中に落ちるはず**（実機では未確認）。段階 3 の前に対策（ファームの名前探索をこの読み込みに置き換える、または embedded_sdmmc の LFN の経路を避ける）を考える。
- 大きさ（thumbv7m、opt-level z、fat LTO の試験用ハーネス）：FAT32 で約 2,440 B（うち約 580 B は fat.rs の mount / next_cluster と重複）、fat16 込みで約 2,670 B。walk は fat.rs の lookup（1,292 B）も置き換えられる。段階 5 での正味の削減は未測定。
- 未実施：Windows で作ったカードのイメージ、GPT・mksdcard の試料（WSL に mkfs.fat・mtools が無い）。
- 関連：R152、`sdmmc-replacement-design.md`（比較のセッションのメモ）。

### R166 g2bench の 2 回目：/pc/ の読み込みと SH-4 の CRC・FNV の速さ（G2 の M0）（Opus）

- `feat/g2bench`（`12bc191a`）を Dreamcast + BBA（dcload-ip 2.0.3、純正 GDEMU の構成、GD-ROM には触れない）で実行。結果：`H:\OpenGDEmu-g2bench\tools\g2bench\host\g2bench_002.txt`（`status=done`）。dc-tool-ip は通常（`-f` なし）。
- **/pc/ の fread**：1 回あたりの時間は大きさにほぼ関係なく **約 26 ms**（1 KiB 25.8 ms、4 KiB 25.8 ms、16 KiB 27.8 ms、64 KiB 33.8 ms）→ 1 KiB 38 KB/s、4 KiB 154 KB/s、16 KiB 575 KB/s、**64 KiB 1,894 KB/s**（32 MiB を 17.3 秒、CRC 一致）。固定費 ≒ dc-tool-ip の `-f` なしの 25 ms の待ち（R164 の解析どおり）。stdio を通さない `read()` も同じ（4 KiB 153 KB/s）。今回は 16 KiB・64 KiB でも `error: 10055` は出なかった（1 回目の約 105 ms / 回と 10055 の理由は不明のまま）。
- **SH-4（64 KiB バッファ）**：CRC-32 18,162 KB/s、FNV-1a 16,880 KB/s、両方で 8,753 KB/s（netgd-recv と同じ実装）。
- **2 つのスレッドで読み込みと計算を重ねる**：直列 1,559 KB/s、重ねても 1,559 KB/s で**効果なし**（読み込みだけ 1,906 KB/s、計算だけ 8,746 KB/s）。dcload の /pc/ の呼び出しの間は、もう一方のスレッドも進まないとみられる（固まりはしない）。
- G2 への意味：BBA 経由の送り手を dcload の /pc/ にすると、64 KiB 単位で上限は約 1.9 MB/s、計算と重ねられない。g2-perf-plan の「fread と書き込みの重ね」は dcload の /pc/ では使えない（netgd-send の本来の経路の UDP なら別）。次は `-Fast`（25 ms の待ちを外す）で比べる。
- 関連：R164、`docs/research/g2-perf-plan.md`。

### R167 g2bench の 3 回目：dc-tool-ip の `-f`（Fast）で /pc/ の読み込みは約 25 倍（Opus）

- `feat/g2bench`（`12bc191a`）を `dc_auto.ps1 -Fast`（dc-tool-ip に `-f`）で実行。結果：`H:\OpenGDEmu-g2bench\tools\g2bench\host\g2bench_003.txt`（`status=done`、エラー・10055 なし、CRC 一致）。
- **/pc/ の fread（`-f` あり、括弧内は R166 の `-f` なし）**：1 回あたり 1 KiB 0.93 ms（25.8）、4 KiB 1.48 ms（25.8）、16 KiB 3.19 ms（27.8）、64 KiB 13.8 ms（33.8）→ 1 KiB 1,074 KB/s（38）、4 KiB 2,693 KB/s（154）、**16 KiB 5,009 KB/s**（575）、64 KiB 4,639 KB/s（1,894）。固定費は約 0.9 ms、残りはおよそ 4〜5 MB/s の転送。64 KiB が 16 KiB より少し遅いのは、64 KiB で PARTBIN の欠けの再送が起きている可能性（未確認）。
- SH-4 の CRC-32・FNV-1a は R166 と同じ（18,162・16,881 KB/s、両方 8,753 KB/s）。
- **スレッドで重ねる**：直列 2,716 KB/s → 重ねて 2,950 KB/s（**+9 %**、読み込みだけ 4,474、計算だけ 9,099）。`-f` で読み込みの待ちが減ると、わずかに重なる。
- G2 への意味：dcload の /pc/ を送り手にするなら `-f`・16 KiB 単位で約 5 MB/s（BBA の ELF 送信 4.3〜5.5 MB/s と同程度）。読み込み（`-f`・16 KiB）と CRC・FNV の両方の計算を直列にすると約 2.7 MB/s（計算だけなら両方で約 8.7 MB/s が上限、R167 の訂正：計算そのものが 2.7 MB/s で頭打ちになるわけではない）。片方だけにすると直列の鎖は約 2〜2.5 割速くなる見込み（推定）。g2-perf-plan の中心の見積もり（0.88 MB/s）は `-f` なしの値に近く、`-f` ありでは書き込み側（SD・G1）が律速になりうる。
- 関連：R166、`docs/research/g2-perf-plan.md`。

### R168 取り込みの準備：merge/batch8（batch7 + 8 本）とローカル CI（Opus・比較のセッション）

- `merge/batch7`（main `e4995981` から）：docs/r146-r159、docs/g2-perf-plan、ci/size-gate（`tools/fwsize/check.py --gate-2e`：`.image_pad` の手前までの使用量を 122,880 と比べる。リンカーと同じ点で失敗）、tools/ci-local（この PC で build.yaml と同じ確認、約 17〜30 分）、fix/name-trim-cfg（VT の扱いの統合、256 B を超える GAME.CFG は最後の改行まで）、fix/audio-cdi-format（R155）、feat/fpga-regs（R163）、feat/gdprobe-seq17、feat/pinfind-supra（R162）、fix/r159-devreset（R163、レビューの修正 `528ed203`）。ローカル CI で確認（netgd-send の 1 件は Windows の予約ポートによる不安定、後で修正）。
- `merge/batch8`（batch7 から）：fix/test-robustness（netgd-send の予約ポート、netgd-fwupd の CRLF）、fix/expect-cdbst-carry（テストだけ）、docs/g2-perf-plan-m0（R166・R167 の実測）、fix/sdmmc-lfn-panic（embedded-sdmmc 0.9.0 を同梱し LFN・BPB の 0 除算・範囲外クラスタ・循環するディレクトリを直す、R165）、feat/fatrd-host（自前の FAT 読み込み、ホストだけ）、fix/fat-crafted-card（fat.rs の細工カード対策）、fix/head-pos-sticky-err（REQ_STAT のヘッド位置・ERROR の保持、FPGA の変更込み）、tools/ci-local-steps。
- レビュー：fix/sdmmc-lfn-panic・fix/fat-crafted-card・fix/head-pos-sticky-err・feat/fpga-regs・fix/r159-devreset・fix/name-trim-cfg・ci/size-gate はすべて Fable がレビューし、指摘を直した。
- 確認：`merge/batch8` `e872dee7` でローカル CI 38 / 38 OK（約 17 分）、その後 `1e7cf7fe`（ci-local の手順の追加）で関係する手順を確認。2E release-z の使用量 117,232 B、上限 122,880 B まで 5,648 B。
- 実機：NetGD はまだ実機で動かしていない。純正との差は R152 の総点検の方法で、記録 15〜20 について REQ_STAT・ERROR・DEVICE RESET・同じフォルダへの再切替がすべて一致（D10・D14・D15 と予測の限界を除く）。
- 関連：R146〜R167。

### R169 Supra の af_map の RETIMING が FF のイネーブルと同期リセットを壊す（ピン探しと本体コア）（Sonnet・Opus）

- ピン探しのゲートレベル・シミュレーション（`feat/pinfind-gatesim`、`32c9e8e9`、Sonnet）：`gatesim.py` が Icarus Verilog 12.0 で動く（`alta_sim.v` から要るモジュールだけ取り出す）。段階 0 と osc の短縮版（`gen.py --prescale 1 --start 8`）で同時に Low は最大 1 本。ただし配置配線後は 1 周で止まらず、最後のボール 131 を駆動しないことが分かった。
- 原因（`733d293f`、Opus）：**Supra 2026.03.b0 の `af_map.tcl` が既定で走らせる RETIMING（dfflegalize の前の Yosys 0.61 `abc -markgroups -dff -D 100`）**。ABC は FF を素のラッチとして扱い、イネーブルと同期リセットをあとで付け直すので、イネーブル中だけ効く同期リセット（`$sdffce`）が常に効くリセット（`$sdffe`）になり、`scorr`・`retime` が誤ったモデルで回路を変える。マップ直後の .vqm で既に誤り（Yosys の途中段を書き出して、RETIMING の前は正・後は誤と確認）。最小再現 `if (en) c <= (c == 131) ? 0 : c + 1;`。Supra のシミュレーション用モデルにも欠陥（`dffeas` が ena・sclr・sload を無視、`cycloneive_lcell_comb` の cin が未接続）。
- ピン探しの修正：コアの 1 周の終わりを FSM の外に書き直し、`build.sh` は `PinFind.pre_map.asf` に `set RETIMING "None"`、map.log で DFFLEGALIZE の前に ABC があれば止める。osc の短縮版は 132 本すべて駆動し 1,436.5 µs で停止（.vqm と RTL のパッドの変化 8,977 行が一致）、段階 0 合格、ring も初めて判定でき合格（1,781.2 µs で停止）。
- **本体コア（`fix/agm-no-retiming`、`406272f3`、Opus）**：RETIMING ありでは **`core.cdda.pair_valid`（定数 1 をセットする FF）が消えて音声 FIFO が読まれず CDDA が無音**、`$sdffce` の 2 個のうち `cdda.shift[0]` は右チャンネルの LSB が常に 0（`cdda.sdat` は影響なし）。`fpga/agm/build.sh` も同じ方法で RETIMING を止めた。マップ後の .vqm（fixio の前）を直したセルモデルで上位から動かし、RTL とトレース 1,782 行が一致（RETIMING ありは無音、FIFO の量は 16 のまま）。
- 比較（仮ピン、既定のシード / シード 1）：LUT 2,060 → 2,241、FF 1,107 → 1,115、48 MHz 系 Fmax 90.6 / 91.3 → 97.9 / 92.7 MHz、LZMA 40.5 → 42.1 KB。**R99・R106・R158 の大きさ・資源は RETIMING ありの値**。配置配線後と実機は未確認。
- 両方とも `merge/batch8` に取り込み済み（`f59d3a57`）、ピン探しのテストは通過。
- 関連：R99、R106、R145、R158、R162。

### R170 REQ_STAT のヘッド位置と ERROR の保持（fix/head-pos-sticky-err、R168 で取り込み済み）（Opus）

- 担当：Opus（サブエージェント）。ブランチ `fix/head-pos-sticky-err`（`bd056e85`・`ab0206a4`・`923ca440`・レビューの修正 `be107575`）、`merge/batch8` 経由で main（`76047d42`）に取り込み済み。Fable がレビュー。
- 純正の規則（記録 01〜20 を全部見直した）：REQ_STAT のバイトは [0] 状態、[1] 形式|0xF、[2] CTRL/ADR、[3] トラック、[4] インデックス（常に 01）、[5〜7] FAD。**CD_READ のあとは「開始 FAD + 転送したセクタ数」**（GDI 03：45150 から 7 セクタ → 0xB065 = 45157、CDI 04 で種別違い 5/64/00 のとき → 開始の 0x2E4C）。トラック・インデックス・CTRL はその FAD を含むトラックのもの。状態は 1（一時停止）のまま。マウントと DEVICE RESET で停止位置に戻り、同じフォルダへの再切替では変わらない。電源投入直後（切替前）は BIOS が読んでも待機・FAD 150、Dreamcast のリセット後は lead-out − 2（R130 の残りの説明）。実測は 2 例だけで、1 セクタ・途中で止まった読み込み・範囲外・CD_SEEK・GET_TOC のあとは未確認（seq 21 で確かめる）。
- **ERROR は直前の CHECK の値を保持**（成功したコマンドでは消えない、記録 15〜20 のレジスタのポーリング）。gdprobe のコマンドごとの行の `err=0x00` は、成功のときに ERROR を読まないためで矛盾しない。
- NetGD：`discimg::atapi::read_end_fad`・`read_head_start`・`rest_fad` と ide.rs の `LAST_READ_FAD`（ホストに実際に届いたセクタ数だけ進める、範囲外・転送前に断った読み込みでは動かさない、ハードリセットでは切替済み・一時停止・停止位置に、CD-DA を止めたらその位置）。FPGA は PACKET の書き込みで ERROR を消さない、ファームは成功時に ERROR を書かない（パケット側だけ）。古いビットストリームでは従来どおり成功後 0x00。
- 予測（記録 15〜20）：REQ_STAT とレジスタのポーリングの ERROR はすべて一致。2E release-z は +256 B。実機は未確認。
- 関連：R130、R156、R159〜R164、R168。

### R171 merge/batch9：handle_packet の縮小・切替の完了の順番・予測の修正・ピン探しの段階 0 / 1 の作り直し（比較のセッション・Sonnet・Opus）

- `perf/handle-packet-replies`（`2acc2dbc`・`b859095e`、比較のセッション）：決まった形の 8 つの応答（REQUEST_SENSE・REQ_STAT・REQ_MODE・REQ_ERROR・GET_TOC・REQ_SES・GET_SCD・VENDOR_71）を 1 つの `small_reply()` で作って 1 回の `send_data_in().await` にし（R152 の案 A）、4 か所を `finish_ok()` に（案 C）。送るバイト・エラーの経路・センスと UA を消す時機・レジスタの書き込み順は同じ（Opus が読んでレビュー）。2E のゲートの使用量 −448 B。4E は defmt の展開で約 600 B 増えたので、ログの重複を消して main 以下に戻した。案 B（`sweep`）は前提が違い見送り。
- `fix/switch-complete-first`（`a9294be2`、Sonnet）：`52 82 n`・`52 81` で `mounted()` が SECNR 0x06 を書いてから `finish_ok` していたのを、完了（0x50、SECNR は前の値）→ 0x06 の順に（純正の記録 15〜18 のイメージへの切替と同じ）。窓の起点・UA・NOT READY は変えていない。純正は完了から 0x06 まで 3〜6 ms、NetGD は数 µs（未調整）。
- `fix/switch-empty-folder`（比較のセッション）：空のフォルダ・媒体なしへの切替では、純正は 1 ms 以内に 0x06 を出す（記録 17 の img=7）ので、その場合だけ 0x06 を書いてから完了する（読み込むものが無いので早い、という仮説。実機未確認）。
- `fix/expect-regpoll-dc`（`2827ad2c`、比較のセッション）：予測のレジスタのポーリングの最初のサンプルと、seq 20 の DEVICE RESET 中のコマンド（`--devreset-cmd`）。記録 20 の img=4 DC100 で純正の再検出が約 104 ms で終わった 1 回（他は 150 ms）は予測しない。
- `docs/plan-batch8`（`59e38655`、Haiku）：PLAN.md の「いまの状態」と stock-gdemu-flow.md を R169 まで。
- `feat/pinfind-stage0-v2`（`ff901f9a`、Sonnet）：R169 の RETIMING の修正のあとで段階 0・1 を作り直した。段階 0 のビットストリームは前と同じ（`f377fe36…`、ロジックが無いので RETIMING の影響なし）、段階 1（4 本）は `1a1136ef…`（前のものは使わない）。ゲートレベルのシミュレーション：段階 0 は 300 ms で Low 0 本、段階 1 の短縮版は 4 本すべて駆動・同時に Low 最大 1・1 周で停止。`FIRST_RUN_ja.md` に新しいハッシュと RETIMING の注意を書いた。
- 確認：`merge/batch9` でローカル CI 41 / 41、2E のゲート 116,880 / 122,880（残り 6,000 B、空のフォルダの修正の前）。純正との総点検で記録 15〜18 の残りは予測の限界と D10・D14・D15 だけ（空のフォルダの修正のあと再確認）。
- 関連：R152、R155、R159〜R170。

### R172 純正のヘッド位置の規則（seq 21）と NetGD の修正（Opus）

- 記録：`docs/research/probe-records/stock_20261122_21_head-position.txt`（gdprobe `feat/gdprobe-seq21` `ca5a77c4` の `head_probe`、`images=4,3,10,11`、`abort=0`）。
- 純正の規則：
  - **成功した CD_READ は「開始 FAD + 送ったセクタ数」**（1・2・7・16 セクタ、HIT、GDI の音声、音声だけの CDI 11 もすべて `d_end=+0`）。
  - **拒否された CD_READ はヘッドを要求の開始 FAD へ動かす**：種別違い 5/64/00（img=4 CHK24 → 14353、img=3・10 CHK28）も、範囲外 5/21/00（img=4・10 の AUD1 / AUD7 → 3075 / 6001）も同じ。拒否なのに動かなかった例は無い。
  - TUR・GET_TOC・REQ_SES・2 秒の放置では動かない。状態は常に一時停止。GET_SCD の絶対位置・トラックは REQ_STAT と一致。
  - CDI 04・10 の FAD 3075 / 6001 は、音声トラック 1（FAD 150〜451）のデータの後とセッション 2（トラック 2、11852）の前の**隙間**。純正は 5/21/00 で即答し、REQ_STAT は**トラック 2**（CTRL 4・idx 1）とその FAD を返す（隙間は次のトラック、ただし直前のトラックを保持した場合と区別できない）。GET_SCD の相対位置欄は FAD によらず `07 d6 7c`（理由不明）。
- NetGD（`fix/head-rule-seq21` `eebf671a`、main `0235de75` から、未取り込み）：`read_head_start` を「件数 ≥ 1 で開始が FAD 150〜最終トラックの終わりなら拒否されても開始へ」（リードアウト以降・150 未満・件数 0 は未測定なので動かさない）。新しい `head_track` で隙間は次のトラック、どのトラックにも無い開始は 5/21/00（旧は 5/00/00）。予測（expect.rs）が seq 21 の HD_ 行を出せるようになり、記録 21 との差は img=0・GDEMU_VERSION・HD_END1 の 2,324 B（form2-sectors はオフ）・隙間での GET_SCD の相対欄だけ。discimg 162 件・test_expect 21 件・4 種のビルドが通過、2E は +192 B（残り 5,808 B）。実機は未確認。
- 次（seq 22）：トラック 1 を読んだ直後に隙間を読む（次のトラックか直前の保持か）、リードアウト、GDI の領域の間の隙間、FAD 150 未満、件数 0。
- 関連：R163、R170。

### R173 純正の隙間・リードアウト・FAD 150 未満の読み込み（seq 22）（Opus）

- 記録：`docs/research/probe-records/stock_20261122_22_gap-leadout-low.txt`（gdprobe `feat/gdprobe-seq22` `bd4cb887` の `gap_probe`、`images=4,3,10`、`abort=0`）。件数 0 は許可リスト（1〜64）の外なので送っていない。
- 速報（詳しい規則は `fix/head-rule-seq21` の担当が調べる）：
  - CDI 04・10：FAD 150（トラック 1 の音声、2,352 B）と FAD 11851（トラック 2 の直前、2,324 B ＝ Form 2 の領域）はどちらも読める。読めない隙間はその間（seq 21 の 3075・6001 は 5/21/00）。
  - **リードアウト（= lead-out、+1、+100）**：5/21/00、ヘッドは要求の FAD へ動き、REQ_STAT は**最後のトラック**（CDI 2・GDI 3、CTRL 0x41）【R174 で訂正：位置を含む → 次 → 最後のトラックの順】。GET_SCD の相対欄は 513660（0x07D67C、seq 21 の隙間と同じ値）。
  - **FAD 150 未満（0・100）は読める**（CDI 2,352 B、GDI 2,048 B）。ヘッドは開始 + 1、REQ_STAT はトラック 1・**インデックス 0**、GET_SCD の相対欄は 149・49（インデックス 1 までの残り）。
  - **GDI の領域の間（1506〜45149）**：1505 は読める、1506・23328 は 5/21/00 でヘッドはその FAD・トラックは 3（次のトラック）、**45149（HD のトラック 3 の直前）は読める**（2,048 B）。
- 関連：R170、R172。

### R174 純正の読める範囲・インデックス・相対欄の規則（seq 21・22 の詳しい読み）と NetGD の修正（Opus）

- 担当：Opus（サブエージェント）。ブランチ `fix/head-rule-seq21`（`eebf671a`・`152b8c0d`、main `0235de75` から）。未取り込み。**R173 の速報の訂正**：リードアウトで REQ_STAT が返すのは「最後のトラックを保持」ではなく「位置を含むトラック → 次のトラック → 最後のトラック」の順（GDI の `GP_HDG_REF`：トラック 2 の最終セクタ 1505 を読んだ直後の位置 1506 で trk=3）。
- 純正の規則：
  1. セクタ数 1 以上の読み込みは、成功・拒否・開始位置にかかわらずヘッドを開始 FAD へ（成功ならさらに + 送ったセクタ数）。件数 0 は未測定。
  2. 読める範囲は各トラックの **[開始 FAD − 150, データの終わり)**。前の 150 セクタ（プリギャップ）はそのトラックのセクタとして読める（FAD 0・100 → トラック 1、GDI 905・CDI 11851・GDI 45149 も成功。CDI 04 の 11851 は Form 2 の 2,324 B、CDI 10 は 2,048 B）。
  3. 範囲の外から読み始めると 5/21/00（CDI のセッションの間、GDI の 1506〜44999、リードアウト以降）。
  4. REQ_STAT・GET_SCD：トラックのデータの上は idx 1・相対欄 = 位置 − 開始、プリギャップの中は **idx 0・相対欄 = 開始 − 位置（残りの数）**、それ以外（隙間・リードアウト）は idx 1・相対欄 = **513660（0x07D67C）**（seq 21 の `07 d6 7c` もこれ）。
- NetGD（`152b8c0d`）：プリギャップの読み込みは 0 で埋めて返す（CDI ファイルのプリギャップも 0。GDI で純正が返すデータは未記録）、**FAD 150 未満を LBA 0 として返していた不具合を直した**、5/21/00 はどのトラックにもプリギャップにも入らない開始だけ、`head_index_rel` でインデックスと相対欄を純正に合わせた。予測（expect.rs）が seq 22 の GP_ 行も出せるようになり、記録 21・22 との差は img=0・GDEMU_VERSION・CDI 04 の Form 2 の 2,324 B（form2-sectors はオフ）だけ。discimg 165 件・test_expect 22 件・ビルドが通過。2E は main から +512 B（残り 5,488 B）。実機は未確認。
- 次（seq 23 の候補）：GP_ の読み込みに CRC を付けてプリギャップの中身（特に GDI）を確かめる、件数 0（許可リストの変更が要る）、プリギャップからトラック本体にまたがる読み込み。
- 関連：R170、R172、R173。

### R175 g2netbench：KOS の TCP（NGTP）での受信の速さ、64 KiB のフレームが壊れる（G2 の H6）（Opus）

- `feat/g2bench`（g2netbench、Sonnet）：NetGD の G2 の本来の経路は UDP ではなく TCP の NGTP（Dreamcast が WANT、PC が最大 64 KiB の DATA、`menu-app.md` §8、D6）。Dreamcast 側の受け手はまだ無いので、netgd-recv と同じ CRC・FNV を使う計測用の受け手を作った。GD-ROM には触れない。
- 1 回目：`INIT_NET` で KOS のネットワークを立ち上げると黒い画面のまま止まった（ソースからの推定：直結で DHCP を 60 秒待ち、そのあと PC の ARP を上限なしで待つ、しかも画面出力を止めたあと）。→ BBA を手で立ち上げ（DHCP なし、待ち時間に上限、画面に進み具合）（`2428464d`）。
- 2 回目：接続・HELLO・p1・p2 まで進み p3（64 KiB）で PC 側が時間切れ。結果は最後にまとめて送る作りで残らなかった。→ 計測ごとに PC に書く、受信バッファは listen の前に 65,535 に（接続後の SO_RCVBUF では窓が 8 KiB のまま広がらない、と KOS のソースから推定）、計測ごとの時間切れ（`c4f69f83`）。
- **3 回目（結果：`H:\OpenGDEmu-g2bench\tools\g2bench\host\g2net_001.txt`）**：p1（16 KiB・チェックサムあり）**1,539 KB/s**（20 秒で約 30 MB）、p2（16 KiB・チェックサムなし）**2,053 KB/s**（32 MiB を 16 秒）、どちらも大半は受信待ち（TCP が律速）。**p3（64 KiB）は最初のフレームで CRC が合わず（`bad_frame_crc`）**、p4 に入るところで Dreamcast が接続を切った（WinError 10054）。64 KiB + 見出しが受信バッファ 65,535 より大きいことによる KOS の TCP の受信の扱いの問題か、計測用の受け手の組み立ての誤りか、調査中。**D6 の 64 KiB の DATA はこのままでは使えないかもしれない**。
- 関連：R166、R167、`docs/research/g2-perf-plan.md`、`docs/design/menu-app.md` §8。

### R176 純正のプリギャップの中身・境界をまたぐ読み込み・トラック番号の保持（seq 23）（Opus）

- 記録：`docs/research/probe-records/stock_20261122_23_pregap-crc.txt`（gdprobe `feat/gdprobe-seq23` `7bbc250b`、`gap_crc`・`pregap_probe`）。**img=4（CDI 04）の `GP_XEND` で純正が止まり（`ABORT reason=drive-not-answering`）、GDI 03・CDI 10 は記録なし**。
- 純正の規則：
  1. **プリギャップの中身はすべて 0**（FAD 0・1・100・149 の crc `be97ce3f` = 2,352 B の 0、トラック 2 のプリギャップ 11702〜11851 とポストギャップ 15852 の `d0912a98` = 2,324 B の 0（Form 2））。CDI ファイルのプリギャップと同じ。11701・11696 は 5/21/00。
  2. **プリギャップから本体へまたがる読み込みは成功**し、0 のセクタのあとにトラックのセクタが続く（XPRE1：140 から 16 セクタ、crc `053616bb`、XPRE2：11842 から 2,324 B × 10 + 2,048 B × 6 = 35,528 B、どちらもイメージから計算して一致）。ヘッドは開始 + 16。
  3. 隙間からプリギャップへまたがる読み込み（XGAP2）は 5/21/00。
  4. **データの終わりを越えて隙間へ入る読み込み（XEND：444 から 16 セクタ、データの終わりは 451）で、純正は実在する 8 セクタ（正しいデータ）を送ったあと完了せず BSY のまま止まる**。NetGD は転送の前に 5/00/00 で断る方針のまま（純正の止まり方はまねない）。
  5. **どのトラックにもプリギャップにも無い位置では、REQ_STAT・GET_SCD は前回の問い合わせで報告したトラック番号のまま、CTRL 4、相対欄 513660**（150 のあとの 11696 は trk=1・ctl 0x41、11858 のあとの 11694 は trk=2）。番号を変えるのは読み込みではなく問い合わせ。seq 22 の「1505 を読んだあとの 1506 が trk=3」もこれで説明がつく（R174 の「次のトラック」は訂正）。CTRL が定数か次のトラックのものかは未区別。
- NetGD（`fix/head-rule-seq21` `2bdb6703`）：`pregap_read` でプリギャップからの読み込みを 0 埋め + トラック本体で返す、`HEAD_TNO` でトラック番号を保持。予測（expect.rs）が seq 23 に対応し、記録 23 との差は Form 2 の 2,324 B と XEND だけ。discimg 166 件・test_expect 23 件・ビルドが通過、2E は残り 5,104 B。実機は未確認。
- 次（seq 24）：XEND を外して（または最後に回して）CDI 10・GDI 03 を先に、GDI のプリギャップ（905・45149・FAD 0）の CRC を取る。
- 関連：R172〜R174。

### R177 GDEMU 6.0 の SWD が応答しない（Pico + debugprobe、原因は未解決）（比較のセッション）

- 構成：Raspberry Pi Pico（debugprobe v2.3.1、`probe-rs list` で見える、probe-rs 0.32.0）を 7 ピンヘッダにはんだ付け。ヘッダの向きはユーザーが確認：**SD カード側の端が 1 番、反対の端が 7 番（GND）**（`docs/gdemu60-header-orient` `04590734`）。Pico の GP2 → ヘッダ 5（SWCLK）、GP3 → ヘッダ 4（SWDIO）、GND → ヘッダ 7（Pico の裏の印字で確認、導通あり、ショートなし）。
- 結果：**デバッグポートがまったく応答しない**（`probe-rs info --protocol swd` を 100 kHz・10 kHz・Dreamcast の電源を入れる前後 60 秒、既定の DP と multidrop の両方で "No target responded"）。`fwbackup check` も失敗（そのとき BAD_CHIP_NAME と誤表示 → `fix/fwbackup-no-target` `b6ed93fe` で NO_TARGET に）。
- 確認できたこと：電源は来ている（Dreamcast が BIOS メニューのときヘッダ 1・4・5 が 3.3 V）。チップは ATSAM3U2E AU（LQFP144、1 番ピンは「U1」の白丸の角）。データシート（doc6430F、表 4-1）で 7 番ピン = TMS/SWDIO、9 番ピン = TCK/SWCLK を確認（R115・R116 と一致）、1 = TDI、4 = TDO、11 = NRST、137 = ERASE、138 = TST、141 = NRSTB、142 = JTAGSEL。ヘッダ 2〜5 からは U1 への配線と R1〜R4 への配線が出ていて、R1・R2 は約 95 kΩ（直列ではなく引き上げ／引き下げと見られる）。
- 判断：データシート（§9.1.3、§21.4.3.6）ではセキュリティビットはメモリなどへのアクセスを禁じるだけで、DP が応答しなくなるとは書かれていない（一般に ID は返す）→ **「ロック」だけでは説明しにくい**。残る候補：JTAGSEL（142）または TST（138）が High（SW-DP は JTAGSEL が Low のときだけ）、Pico の SWD 出力側の問題。未実施：Pico の自己テスト（別のターゲットでの確認）、JTAGSEL・TST の抵抗の測定（0.5 mm ピッチで難しい）。
- ユーザーの判断で調査はここで止めた（「時間の無駄だからいいよ」）。**ERASE には触れていない**。U1 の左の辺、137 番ピンの高さの横にある銅のパッドが ERASE のテストパッドとみられる（触らない）。詳細は比較のセッションのメモ `swd-gdemu60-20261122.md`。
- 影響：純正ファームのバックアップも NetGD の書き込みもできないので、NetGD の実機での起動はまだ先。
- 関連：R115、R116、`tools/fwbackup/README_ja.md`、INSTALL.md §6。

### R178 g2netbench の 5 回目：16 KiB は約 2 MB/s、窓より大きいフレームは止まりかけ、UDP の取りこぼし（G2 の H6）（Opus）

- `feat/g2bench` `4a374aa0`（受信の窓 20 KiB、listen の前に SO_RCVBUF）。Dreamcast の電源を入れ直してから実行。結果：`H:\OpenGDEmu-g2bench\tools\g2bench\host\g2net_003.txt`（`status=done`、`pc_all_ok=1`、**8 回の計測すべてで CRC 一致、接続も切れなかった**）。
- TCP（NGTP、WANT 1 つずつ）：16 KiB・チェックサムあり **1,566 KB/s**、16 KiB・チェックサムなし **2,133 KB/s**（32 MiB を最後まで）。**32 KiB・48 KiB・64 KiB（同時 1・2）は 4〜6 KB/s**（20 秒で 2〜3 フレーム）＝ フレームが窓より大きいと、KOS が `recv` で窓を開けても ACK を送らないため、PC のゼロウィンドウの確認を待つたびに止まる（R175 の分析どおり）。データは壊れていない。
- UDP（4,000 × 1,400 B のバースト）：毎秒 2,500 個で 686 個（17 %）の取りこぼし（2,830 KB/s）、毎秒 1,200 個で取りこぼしなし（1,641 KB/s）。
- G2 への意味：**KOS 2.3 の TCP のままなら、DATA は 16 KiB 以下・窓 20 KiB 前後で約 2 MB/s が上限**（64 KiB の D6 は使えない：窓を広げると順番違いのセグメントでデータが壊れ（R175）、窓より大きいとほぼ止まる）。速くするには KOS の TCP を直す（`seq == rcv.nxt` の確認、窓を開けたときの ACK）か、独自の UDP 転送（R7）。
- 関連：R166、R167、R175、`docs/design/menu-app.md` §8（D6）、`docs/research/g2-perf-plan.md`。

### R179 純正の GDI のプリギャップ・トラックの外の CTRL（seq 24）と予測の対応（Opus）

- 記録：`docs/research/probe-records/stock_20261122_24_pregap-ctl.txt`（gdprobe `feat/gdprobe-seq24` `fcd7123e`、`images=3,10,11,4`、`risky_cross=off`、`ctl_probe=on`、`abort=0`）。
- **GDI 03 のプリギャップも全部 0**：FAD 0〜149 と 45000〜45149 は 2,048 B の 0（`f1e8ba9e`）、756〜905 は 2,352 B の 0（`be97ce3f`）。CDI 10 の 11702〜11851、CDI 11 の 452〜601 も 0。GDI の 750・755・44994・44999 は 5/21/00。プリギャップの属するトラックの形式で 0 埋め（前のトラックの末尾やファイルの手前のバイトではない）。
- **トラックの外の CTRL は定数 0x41**：音声だけの CDI 11 のリードアウト + 1 は、リードアウト項目・最後に読んだトラック・前の問い合わせがすべて CTRL 0x01 なのに `ctl=0x41`。GDI 03 で音声トラック 2 を読んだあとの 755 も 0x41。トラック番号はどこでも前の問い合わせのまま（R176 と同じ）。
- 安全な方のまたがる読み込み：XPRE（プリギャップ 10 セクタ + トラック 6 セクタ）は GDI・CDI 10・CDI 11 のすべてでイメージの CRC と一致、隙間から始まる XGAP は 5/21/00。データの上から始まる XGAP・XEND・XLD・XLO は送っていない。
- NetGD（`fix/head-rule-seq21` `2bdb6703`）は **seq 21〜24 の HD_・GP_ の行すべてで純正と一致**。違いは CDI 04 の Form 2 の 2,324 B（form2-sectors はオフ）と記録 23 の XEND（純正は止まる、NetGD は 5/00/00）だけ。`f0e2133e`：予測が seq 24（`--risky-cross off`・`--ctl-probe`）に対応、form2-sectors のときは Mode 2 のトラックのプリギャップを 2,324 B の 0 で返す（2,324 B と 2,048 B が混ざる XPRE2 は未対応）。discimg 167 件・test_expect 24 件。2E は残り 5,104 B。
- 関連：R172〜R176。

### R180 ロック前提での準備：ERASE 後の立ち上げ計画・census ファーム・ドキュメント（Opus・Sonnet・比較のセッション）

- 判断（2026-11-22、判断の記録）：GDEMU 6.0 の MCU はロックされているとみなし、純正ファームのバックアップはできない前提で進める。ERASE はしない（ユーザーが決める）。
- `docs/locked-6.0`（`e19508ef`、Sonnet）：INSTALL.md・fwbackup の README・PLAN.md・README.md を、ロック前提に（6.0 の SWD は NO_TARGET が普通、バックアップ不可、ERASE で純正ファームと純正の更新の仕組みを永久に失う、NetGD と実ピンのビットストリームが動くまで使えない、2 枚目を勧める）。
- `docs/install-routes`（`9ca8124a`、比較のセッション）：SWD を使わずに入れる道は無い（純正の `GDEMU.FW` の形式・署名は非公開で、通すには保護の解析が要り方針外。NetGD の設計も最初の 1 回は SWD）。安い順の残りの手：Pico の自己テスト、JTAGSEL・TST の抵抗、2 枚目の 6.0。
- `docs/gdemu60-bringup`（`a99bd816`、Opus）：`docs/research/gdemu60-bringup.md` に ERASE が消すもの（フラッシュ・全ロック・GPNVM0/1 → ROM の SAM-BA で起動）、直後の SWD の手順（CHIPID 0x281A0761、GPNVM の読み方）、**今（ロックのまま無電源で）できる測定 N1〜N17**（3.3 V、NRST、JTAG の線、PS の線の引き上げ、MSEL1、LED、ボタン、SD、UART のヘッダ、電源など。137 番の近くは最後か避ける）、ERASE の前にしかできないこと（純正の PS の波形、純正のままの基板外給電の予行）、census → ピン探し → 実ピンの .asf → `fpga/agm/build.sh --pins` → NetGD の順番と止まる条件、用意するもの。probe-rs 0.32.0 の `atsam3u_128` を逆アセンブルし、`download` の最後で GPNVM1（フラッシュから起動）を自分で立てることを確認（OpenOCD は立てない。`0x5A00000B` はセキュリティビットなので手で打たない）。
- 同じブランチに **`census` ファーム**（`--features census`、`common/pincensus` ホストテスト 12 件、CI に追加）：何も駆動せず、全 96 本の PIO をプルアップあり・なしで分類、v5.5 の PS の 5 本とボタンが未構成の FPGA の形と合うかを判定（`ps-check agree=6 disagree=0`）、ボタン・カード検出の変化を見張る。ERASE 後に最初に書くファームとする。他の構成のイメージは不変。FIRST_RUN_ja.md・pinfind README・fwbackup README・INSTALL.md に、ロックされた基板の手順（B'）と GPNVM1 の注意を足した。
- 事故：共有の `git stash` が worktree をまたいで別のエージェントと入れ替わった（census と pregap の変更）。両方とも元に戻した。以後、エージェントへの指示で stash を禁止する。
- 関連：R115、R116、R142〜R145、R162、R169、R177。

### R181 プリギャップから始まる読み込みは次のトラックとして扱う・プリギャップのセクタの大きさ（比較のセッション）

- `fix/pregap-start-track`（`35b7ab60`）：純正の記録 02〜24 の全面比較（main `3ddbebb2`、機能ありで 110 件、うち新しい差は CDI 04 の GP_XPRE2 と記録 23 の XEND だけ）とレビューから。
- プリギャップの中から始まる CD_READ は、種類の確認（5/64/00）も長さの確認（5/00/00）も**そのトラック（次のトラック）**として扱う（`atapi::track_of_start` をファームと予測で共用。以前のファームは読む量が次のトラックを越えると前のトラックで判断していた）。GDI 03 の FAD 900 × 700 の Mode 1 指定は 5/64/00（旧 5/00/00）。
- 純正のプリギャップの 0 のセクタは、**そのトラックが送る大きさ**（`0x20` で実測）：音声 2,352、Mode 1 2,048、CDI の Mode 2 は 2,324（本体が Form 1 でも）。GP_XPRE2 = 10 × 2,324 + 6 × 2,048 = 35,528 B。form2-sectors のときは 1 回の転送に 2,324 と 2,048 を混ぜて送る（機能なしは従来どおり 2,048）。予測も一致。2E は +224 B（残り 4,880 B）。
- 関連：R174、R176、R179。

### R182 純正の DMA の読み込み（seq 25、途中で DMA の試験が止まった）（Opus）

- 記録：`docs/research/probe-records/stock_20261123_25_dma.txt`（gdprobe `feat/gdprobe-seq25` `1dc86a63`、G1 DMA を KOS の g1ata.c を参考に直接設定、`images=3,4,11`、`abort=0`）。
- **データトラックの DMA は純正で動く**：GDI 03 で 1・2・7・16 セクタ（2,048 B の倍数、32 の倍数）すべて `dma_done=1`・`extent = exp`、PIO で読み直した CRC と一致（16 セクタ 32 KiB を 7.9 ms）。ヘッドの位置も PIO と同じ（開始 + セクタ数）。
- **音声 1 セクタを 32 の倍数に切り上げた長さ（2,368 B）で DMA すると終わらない**（`dma_done=0`、`extent=2336`、`aborted=1`）→ `DM_STOP` で以降の DMA の試験（長さちょうど・音声 7 セクタ・速さ）はすべて飛んだ。純正は 2,352 B ちょうどしか送らず、2,368 B を待つ G1 DMA が終わらないとみられる。NetGD の 32 の倍数でない DMA の扱い（R148・R171・R181 の注意）を決める材料なので、長さちょうど・切り下げ（2,336）を先に回す seq 25b を作る。
- 関連：R123、R148、R171、R181。

### R183 純正の音声の DMA：長さちょうど（2,352 B）は終わる、32 B に切り下げると固まる（seq 25b）（Opus）

- 記録：`docs/research/probe-records/stock_20261123_26_dma-exact-floor.txt`（`feat/gdprobe-seq25` `adb0369f`、seq 25b、`dma_modes=exact,floor,pad`）。
- データ 1・2・7・16 セクタは R182 と同じく正常。
- **音声 1 セクタを長さちょうど（2,352 B）で DMA すると終わる**（`dma_done=1`、PIO と一致）。G1 DMA は 32 B 単位でメモリに書くので、`extent=2368`（要求より 16 B 先まで書く）。R182 の 2,368 B（切り上げ）では、純正が 2,352 B しか送らないので DMA が終わらなかった。
- **32 B に切り下げた 2,336 B の DMA は終わるが、残りの 16 B を抱えた純正のドライブが BSY のまま応答しなくなった**（`DM_A1_floor_POS stat_rc=busy`、`ABORT reason=drive-not-answering`）→ Dreamcast の電源の入れ直しが要る。R176 の XEND に続き、純正が固まる 2 つ目の条件。
- NetGD への意味：ホストは DMA を要求したバイト数ちょうどで組むのが普通で、純正はそれに応じる。NetGD の FPGA・ファームも、32 の倍数でない長さ（音声の奇数セクタ、Form 2 の混在など）をちょうどで送り切る必要がある（G1 DMA は 32 B 単位で書くので、受け手のメモリでは最後のブロックの余りが上書きされる）。
- 次：seq 25c（長さちょうどだけ、音声 1・2・7・16、速さ）。
- 関連：R176、R181、R182。

### R184 本体の FPGA の配置配線後のネットリストと RTL の一致（feat/agm-gatesim）（Opus）

- `feat/agm-gatesim`（`30da7726`）：`fpga/agm/gatesim.py` と `gatesim_tb.v`、`build.sh --gate-sim`。配置配線後の `OpenGDEMU_routed.v`（Supra のモデルをその場で読む）と RTL を同じ上位のテストベンチ（MCU の全スロット、スロット 32・err_lo、ATA の PACKET と PIO、DMA の読み書き、CDDA）で動かし、ピンのトレースを比べる。
- 仮ピン・RETIMING なしで **3,918 行が完全一致**（EXPECT FAIL 0、X 0、clock→Q 0.1 ns でも一致）。`--supra-retiming` では CDDA の FIFO が読まれない差（2,534 行）で止まり、検査が効くことも確認。
- RTL のあいまいさ：ラッパの `audio_div` に初期値が無く RTL のシミュレーションで X のまま（スロット 18 が数えない）→ 初期値 0 を追加（資源は同じ）。`fpga/src/OpenGDEMU.v`（Cyclone II）にも同じ書き方が残る。
- シミュレーションの注意：Yosys の出力の RTL は `-g2005`、Supra のネットリストは `-g2012` でないと正しく動かない。
- 未確認：Supra のモデルがシリコンどおりであること、テストベンチが動かさない範囲（形式的な等価性検査ではない）、実機。
- 関連：R169。

### R185 G2 の転送：KOS の TCP の直しと独自の UDP 転送 g2x（feat/g2-transport・fix/g2-transport-review）（Opus・比較のセッション）

- `feat/g2-transport`（`43e37535`）：(A) KOS の TCP の直し（`tools/kos-patches/net_tcp-rx-fix.patch`：順番どおりのセグメントだけ積む・重なりは切り詰める・`recv` で窓が半分空いたら窓の更新 ACK）。DreamSDK を変えずに直した `net_tcp.c` をアプリに一緒にリンクできる（KOS の `net_tcp.o` の外向きの名前は 2 つだけで、ライブラリの部品は取り込まれない。リンクのマップで確認）。(B) UDP の独自転送 g2x（1,400 B、データグラムごとの CRC、窓 64、選択 ACK、ペース配分）。推奨は (A) を先に（NGTP・netgd-send はそのまま、D6 の 64 KiB × 2 が使える）。比較は `docs/research/g2-transport.md`。
- レビュー（比較のセッション）→ `fix/g2-transport-review`：**(A) の FIN の扱いの穴**（最後のデータが落ちたあとのデータ無しの FIN で、欠けたまま EOF になる）を直した（FIN も番号を 1 つ使う、`f02c1518`）。g2x の再送を 1 個だけ・30〜500 ms の倍々に（`6ba2a1c2`）、その修正が持ち込んだ Karn の曖昧さ（探りの再送の時刻で欠けを誤判定し 48 個を余計に再送）を直した（`9521e3e6`）。Makefile の `.DELETE_ON_ERROR`、転送の終わりの迷子への応答。ホストテスト（直した TCP の判定の模型、模擬の回線）。実機は未確認。
- 関連：R175、R178。

### R186 G2 の Dreamcast 側の受け手 netgd-t2（feat/ngtp-server）（Opus）

- `feat/ngtp-server`（`324028e1`・レビュー対応 `f419e199`）：NGTP のサーバ本体はメニューの `ngtp_srv.c` に既にあった。単体の KOS アプリ `tools/netgd-t2`、WANT の大きさと同時数（`ngtp_srv_set_window`、素の TCP は 16 KiB × 1、直した TCP をリンクする `make tcpfix` は 64 KiB × 2）、DHCP を使わない BBA の立ち上げ、書き込みの関門を足した。
- 書き込みの関門：まず純正に記録 08 と同じ `52 00`（GDEMU のバージョン、純正は 5.20.5 / 2.5.0）を送り、NetGD の 5.20.0 のときだけ `E0 03` を 1 回送る（純正に未知のベンダーコマンドを送らない）。NetGD で SESSION と CHECKSUM があるときだけ書く。`T2_NO_DRIVE=1` はドライブに何も送らない。
- Fable のレビューの対応：短い DATA のあとのデータ付きの DATA は ESTATE（ずれた位置に書かない）、中止の印は要求ごとに消す、`net_init` が動いている間は `net_shutdown` を呼ばない、テストの追加。`ngtp_srv` の不具合（中止の印が次の PUT に残る）も直した。
- ホストテスト netgd-t2 33 件・netgd-recv 53 件・netgd-menu 77 件・netgd-send 108 件。DreamSDK で 5 構成のビルド。実機は未確認（NetGD が載るまでは `T2_NO_DRIVE=1` 版でネットだけ確かめられる）。
- 関連：R175、R178、R185、`docs/design/menu-app.md` §8.3。

### R187 メニューの BBA の立ち上げを DHCP なしに・NOLINK の再試行の落ち（fix/menu-net）（Opus・比較のセッション・Fable のレビュー 2 回）

- `fix/menu-net`（`7417dbc7`・`470839f7`・`24e31684`）：メニューの BBA の立ち上げを netgd-t2 と同じ DHCP なしの手順にし、`net_kos.c` と `nm_netup.c` を 2 つのアプリで共有した。WANT は素の TCP で 16 KiB × 1、直した TCP をリンクするビルドで 64 KiB × 2。メニューも純正に送るのは `52 00` だけ（`fw_probe_netgd`）。
- Fable のレビューで見つかった不具合：KOS 2.3 の `bba_if_start` は、リンクを 10 秒待って失敗すると rx スレッドを残したまま -1 を返す。そのため 2 回目の `net_init` が `assert(bba_rx_thread == NULL)` で落ちる（assert は有効）。ケーブルなしで Y → NOLINK → Y でメニューが止まるところだった。
  - 直し：`net_init` が失敗したらその起動中は最終（「restart the console」）にして、もう `net_init` を呼ばない。`nm_net_shutdown` のあとも呼ばない（`g_net_tried`）。BBA なし・アドレスなしも最終。
- KOS の `net_tcp.c` で、listen のソケットに付けた `SO_RCVBUF` は close で解放されない（20 KiB のリーク）。転送画面に入るたびに漏れていた。listen のソケットを閉じずに残して使い回すようにし、たまった接続は最大 4 本まで捨てる。
- 残る小さい危険（2 回目のレビュー）：残したソケットに PC がつないで消えると約 28 KiB が残る、一覧の画面で PC がつなぐと 1〜2 秒後に拒否になる、Y の約 1 秒前につないだ送信は 1 回切れる。どれもまれなので今は直さない。
- ホストテスト netgd-menu 88 件・netgd-t2 33 件。DreamSDK で 4 構成のビルドが警告なし。実機は未確認（実機の確認の項目 9：Y をもう一度押して落ちないこと、転送画面の出入りで空きメモリが減らないこと）。

### R188 2E の容量を 1,984 B 減らす（perf/2e-size-2）（Opus・比較のセッション・Fable のレビュー）

- 2E の増加の主因は seq 21〜24 の head / pregap の規則（batch10 で +896）と、pregap の開始・form2 の大きさ（batch11 で +544）。構造的には、`wait_host` / `poll_until` の async のループが状態機械の 9 か所に複製されていた。
- `f6ee4289`：`wait_host` を手書きの future `WaitHost` にした（poll は `inline(never)` で 1 つ、cond は `dyn FnMut`）。判定の順・タイムアウト・yield は従来どおり。2E −1,888 B、4E も約 −3.6 KB。
- `b88b4c0d`：`finish_cmd` / `error_status_intrq` で −96 B。ERROR → STATUS+INTRQ → ack の書き込みの順は同じ。
- 2E used 116,336（空き 6,544）。ci-local の builds・tests 19/19、test_expect OK、純正の記録との監査は main と同じ。Fable のレビューで振る舞いの変化なし。ただし ide.rs を通るホストテストはなく、待ちのループ 1 回あたり数十サイクル遅い分は実機で未計測。

### R189 G2 の実機：g2x は全パス完走、TCP の停止は poll() のデッドロック（diag/p4-watchdog・merge/batch14）（Opus・比較のセッション・Fable）

- g2x（2026-11-23、純正 GDEMU + BBA）：全パス完走、壊れたパケット 0。x1 は 20 秒の制限で終了。検査なし x4 が 2,602 KB/s、パケットごとの CRC ありの x2 が 2,306 KB/s、ファイル全体の CRC もありの x5 が 1,848 KB/s。PC の NIC はパブリックのプロファイルのままで UDP の ACK が届いた。
- `g2netbench_tcpfix` は p3〜p4 で Dreamcast が止まった。止まる場所は実行ごとに違った。ハングの記録（SH-4 の WDT、`diag/p4-watchdog`）で **`mutex_cycle=tid 1 -> tid 6 -> tid 1`** を確認：アプリは `poll()` の mutex を持ってソケットの mutex を待ち、BBA の受信スレッドはソケットの mutex を持って `poll.c` の `_mutex` を待っていた。
- 直し（`db72a13f`、batch14 では `669baf36`）：g2netbench は `poll()` を使わず、`MSG_PEEK | MSG_DONTWAIT` と非ブロッキングの accept で待つ。修正後は **全 6 パスを 2 回完走**、CRC 一致、ハングの記録なし。
- TCP の値（2 回）：16 KiB × 1 は CRC あり 1,504 / なし 2,047〜2,063 KB/s、64 KiB × 1 は CRC あり 1,604、64 KiB × 2 は CRC あり 1,652 / なし 2,305〜2,306、32 KiB × 2 は CRC あり 1,646 KB/s。
- メニューと netgd-t2 は `poll()` を使わないので、ソース上はこのデッドロックに当たらない。ただし 64 KiB × 2 を実機で通したのは g2netbench だけなので、tcpfix ビルドの既定は 16 KiB × 1 のままにする。

### R190 コントローラーの B の押しっぱなしと確認操作の安全（fix/pad-held）（Opus・Fable のレビュー 3 回）

- netgd-t2 がすぐ終わった原因は、実機の A0 の **B が物理的に押し込まれていた**こと（400/400 サンプルで B が下、ユーザーが戻したあと正常に動作）。戻したあと、`T2_NO_DRIVE` で接続・`EFW` の拒否・`finish`・dcload への復帰を実機で確認。
- `fix/pad-held`：B は、同じパッドで 120 ms 以上・4 サンプル離れたのを見てから数える。上書きの確認は A の解放を見てからの長押しだけ。ありえない状態（全ビット押下など）は承認に使わない。ファーム更新の確認も全ボタンの解放を見てから。メニューのテストのポート選びも直した。
- ホストテスト：netgd-t2 46、netgd-menu 105、netgd-recv 54、netgd-fwupd 1001。パッドの異常系の多くは実機未確認。

### R191 純正の G1 DMA の長さちょうど（seq 25c、記録 27）と NetGD の 32 B に満たない末尾（fix/dma-non32）（Opus・Fable のレビュー 3 回）

- 記録 `stock_20261123_27_dma-exact.txt`：純正は固まらず、20 件すべて `dma_done=1`。音声 2,352 B と 16,464 B の長さちょうどの DMA は PIO と一致し、書かれる範囲は要求 + 16 B、その 16 B は 0（次のセクタではない）。データの DMA は約 4.3 MiB/s。
- NetGD の不具合（OI-04、RTL シミュレーションで再現）：FPGA は 16 ワードたまらないと DMARQ を出さないので、32 B の倍数でない読み込みは末尾が FIFO に残って止まっていた。
- 直し：末尾を 0 で 32 B 境界まで埋める。バイト数と最後の FAD には含めない。Holly が最後のバーストを全部読む場合と長さちょうどで止まる場合の両方を扱い、FIFO が埋め草だけで動かないときは 1〜2 ms で完了する。2E used 116,752（空き 6,128）。
- どちらの読み方かは、NetGD の実機のログ（`lvl=0` か `lvl=pad/2`）でしか決まらない。

### R192 netgd-menu の純正での初回起動（Opus）

- 実機で起動し、`fw 5.20.5` を読んで `NetGD firmware not found` の画面で止まった。純正は固まらず、SD も読まない。START で再起動して GDmenu に戻った（ディスクがあるので BIOS のメニューではない）。
- 小さい直し候補：START の表示 `BIOS menu` は実際の動きと違う。このモニターでは最上段が上端にかかる。

### R193 6.0 の SWD の追加調査と ERASE の判断（Opus・Fable）

- ヘッダ 4・5 と R2・R1 の反対側のパッドの間は約 100〜108 kΩ。**直列かプルアップかは未確定**（どちらの見方にも合わない測定値がある）。
- SWDIO のプルアップを切った debugprobe（`H:\PicoSWD`、リポジトリには入れない）で 5 kHz の `fwbackup check` も `NO_TARGET`。ロック・配線・JTAGSEL・Pico の故障は区別できない。
- Fable の ERASE 前の監査は NO-GO（Pico が未検証、JTAGSEL/TST が未測定、dcload もこの GDEMU から起動）。ユーザーはこれを聞いたうえで、**リスクを承知で ERASE を進めると判断した**（2026-11-23）。実行はユーザーの物理作業で、**この記録の時点では未実施**。

### R194 6.0 の ERASE・census・線の確認（diag/census-probe）（Opus・Fable）

- 2026-11-23、ユーザーがリスクを承知で ERASE を実行。半田なしで、ERASE のパッド（GND まで約 15 kΩ）とヘッダ 1 番（3.3 V）を線でつないだ。純正ファームは消え、元に戻せない。
- ERASE 後は SWD が 100 kHz で安定し、CHIPID 0x281A0761、ロックなし、確認した範囲のフラッシュは FF、GPNVM は 0。census の書き込み後は GPNVM1 = 1。
- census：`agree=6 disagree=0`。ただし 96 本中 94 本が High で、未接続の線も電荷で High に読めるため、この値は PB1 の Low とボタン以外の証拠にならない。実機の操作で PA20（ボタン）、PA1（SD 検出）、カード挿入時の PA3〜PA7 の変化を確認。
- メイン水晶は census の 30 秒窓の実測から約 12.0 MHz。`CKGR_MCFR` の値がずれるのは、低速クロックが内蔵 RC のため。
- 線の確認（`diag/census-probe` 2796f509、未統合）：PA23、PA24、PA25、PB2 をオープンドレインで 1 本ずつ約 0.8 ms Low に引き、ぶつかりはなし。**PA25 を Low にすると PB2 が変化**し、nCONFIG → nSTATUS の見方と一致。PB1 は Low のまま。PA23 / PA24 は反応がなく、DATA0 / DCLK かは未確定。PA0 は Low なので駆動していない。
- 初版（a6fc5f20）は `Primask::Active` の意味を逆に読み、最初の線のあと割り込みが戻らず止まった。線は放されていた。
- Pico の debugprobe は、対象に電源が入った状態で `probe-rs download` のあと通信が固まる（再現）。Pico を抜き、Dreamcast の電源を入れ直してから挿し直すと回復する。原因は未解明。
- 実機のファームは census に戻した。

### R195 ピン探しファームを失敗時に安全にする（fix/pinfind-safe・fix/pinfind-guard）（Opus・Sonnet・Fable）

- 修正前は起動直後から PA23 / PA24 / PA25 を駆動し、失敗時も PA23 / PA24 を駆動したままだった。
- 修正後は事前チェックが通るまで 3 本とも入力のまま。PA25 は Low に引くだけで、PB2 の High → Low（Low の間は複数回確認）→ High、CONF_DONE の Low、PA23 / PA24 の High を確認してから PA23 / PA24 を出力にする。期限切れは PB2 の Low と区別する。すべての失敗経路で PA23 / PA24 を先に放す。
- ホストテストとローカル CI（43/43）は成功。通常の 2E イメージは be721235 と同一。実機では未実行。
- Fable の判定は、統合は GO、stage 0 の実機実行は NO-GO。ビットストリームが未生成で、Dreamcast に挿したままでは未使用ピンが G1 と衝突した場合に電流が制限されない。

### R196 sweep9 の実機 2 回がすべて dead=true だった原因と sweep9b（Opus）

- 担当: Opus。問い: sweep9 の 2 回の実行で全フェーズ `dead=true`、試行行の `us`/`w`/`pw` が 0 だったのはなぜか。
- 結論: ファームは DWT の CYCCNT を起動時に 1 回だけ有効にしていた（sweep9 ELF 0x809f6、`diag::calibrate`）。PFGO 方式の `probe-rs reset` はリセット後にセッションを閉じ、probe-rs 0.32 の `debug_core_stop` が DEMCR = 0 を書く（`probe-rs-0.32.0/src/architecture/arm/sequences.rs:909`、`session.rs:1066`）。これでファームの起動後に TRCENA が落ち、CYCCNT は実行の終わりまで止まった。SYSRESETREQ は DEMCR を初期化しない。sweep8 は電源投入から始めたので起きなかった。cfg の差で初期化が飛んだ箇所はない。
- 根拠: hdr の `ns=2270`（calibrate 時点では進んでいた）、待ちの後の `us=0`、実行後の SWD 読み DEMCR=0・DWT_CTRL=0xb95788ad（TRCENA=0 での無意味な値）。信頼度: 確認済み（ソースと逆アセンブル、ログ）。実機での再現は未実施。
- 修正（sweep9b）: `tb::ensure`（TRCENA、ロックがあれば LAR、CYCCNT=0、CYCCNTENA、進むことの確認）を起動時・10 s 待ちの後・各フェーズ・各線の前で行う。進まなければ SysTick の現在値の積算で計り（`tb=1`）、SysTick も使えなければ何も駆動しない。フェーズの us は SysTick の ms 以上。hold の上限は nCONFIG Low の直後に外す。psmodel `check9` を厳しくした（r・ran・rc・xc・tripped・htrip・dead・tb=2・restored・ncfg_low・mcfg 行）。
- ホストテスト: psload `tests/sweep9.rs` に時刻基準の 5 件、`test_psmodel.py` に厳しい check9・sweep9 の死んだ実行・SysTick の注記。すべて成功。
- ELF: `tools/pinfind/out/netgd-pinfind-sweep9b-f377fe36.elf`（SHA-256 cd2876fa…fb67）。PFGO + `probe-rs reset` の開始はそのままでよい。
- 関連: `docs/research/ag16k-ps-plan-sweep9.md` §12、`mcu/netgd/src/pinfind.rs`（`tb`、`m9`）、`common/psload/src/sweep9.rs`、`tools/pinfind/psmodel.py`。

### R197 sweep9b の結果と ps-sweep10（候補 33 本のボール、プルアップ符号 10 本）（Opus）

- 担当: Opus。sweep9b の実機ログ（H:\PicoSWD\census\sweep9b_20261127.log）を runs doc §16 に記録し、Fable の「Run 2」を ps-sweep10 として実装した。
- sweep9b: ゲート 582/12707、CONF_DONE clk 386719、33 本すべてが M_U・M_C0・M_U2 で 0.2 µs に戻り、M_C1・M_C2 で 1 ms 以上 Low。user mode はファイルの最後の 17 クロックの後。33 本は FPGA の user I/O。衝突なし。psmodel 終了コード 0。
- ps-sweep10: sweep9 のゲートのあと、プルアップ符号 10 本（out-ci/pullcode-run2、長さ・sha256・cksum を build.rs と psload で固定）を順に全量ロード → 残り → 512 クロック → 測定 M → nCONFIG Low。M_U と M_U2。CONF_DONE の予測は「ヘッダのビット数 − 17」で、Fable の 10 個の値と一致し、psmodel のフレームモデル（--model）でも同じ。k3/k4/k5/k8 の半バイトのずれはヘッダのビット数がファイル長 × 8 − 4 のため。
- 判定: 線ごとに 10 ビット（速い 1、1 ms 以上 Low 0、ほか ?）。重み 5 の符号語だけをボールとし、all-0・all-1・ほかの重み・? を分けて出す。予測（Fable、CSV と照合済み）との一致を表示。
- ホストテスト: psload `tests/sweep10.rs` 9 件、`test_psmodel.py` `Sweep10` 6 件。既存のテストもすべて成功。
- ELF: `tools/pinfind/out/netgd-pinfind-sweep10-f377fe36.elf`（SHA-256 6b11c415…f7a3、フラッシュ 96,996 B）。実機では未実行。
- 関連: `docs/research/ag16k-ps-plan-sweep10.md`、`docs/research/ag16k-ps-runs-20261124.md` §16。

### R198 起動の段階 B1 の試験ビルド ps-b1（SD・NETGD.BIT からの PS・SMC）（Opus）

- 担当: Opus。問い：ag16k-boot-plan.md §6 B1 を、G1 を一切駆動しない試験ファームとして作る。
- 結論: `ps-b1`（board-v60、no-board-io、arm は GPBR3 PFGO、バリアントは GPBR2）。R14（PA28）には触らず、g1gate のグループのコマンドはファームに無い（`psload::b1::access_ok`、ホストテストで全アドレス）。(a) HSMCI で SD（12 MHz、bit 3 で 24 MHz）、CID / CSD、FAT32（fat.rs）、ルート、`NETGD.BIT` は v55s と長さ・cksum・CRC-32 0xAFEF43F9 が一致しなければ止まる、01/*.gdi の先頭 3 トラックの 16 セクタの CRC。読むだけ。(b) v55s を SD からハーネスと同じ全量ロード（sweep10::load_measure）で段階 0（ps-slow）〜4（no-op なし）。セクタは CRC が一致したものだけ送る。(c) 最後のロードの保持中に g1gate・core_run（0xB4）・コアの ID・slot 4 の 35 語・読み FIFO の語数を、ビットバン → SMC T0〜T2（v55s.v:44-47 から導いたタイミング）→ DMAC で比べる。
- 根拠: v55s.v:44-47, 116-123（D を出す条件）、g1gate.v:173-183, 470-479（v55g-ep2c5 の g1gate.v、v55s が使うもの）（コマンドは wrapper の読み、グループは R14 Low が要る）、ide_device.py:248, 662, 697（FIFO の消去）。ps-run6g,ps-v55s のビルドは変更前と同じ 122,740 B。
- テスト: psload `tests/b1.rs` 10 件、`test_psmodel.py` `B1` 14 件。既存のテストもすべて成功。
- ELF: `tools/pinfind/out/b1v0.elf`（SHA-256 1ce8628b…650a、フラッシュ 38,744 B、ビットストリームなし）。
- 追記（同日）：Sonnet の書き込み前レビューで安全上の阻害なし。指摘 5 件を直した（D のマルチドライブを SMC の間は外す、SMC を外す前に DMAC 停止・DSB・読み戻し、止める順番を nCONFIG Low の後に線を戻す形に、DMAC の待ちに上限、sd-* との組み合わせを compile_error、終わりに SD の線を入力に）。さらに、ユーザーの実際のカード（01 は GDmenu の CDI だけ）に合わせ、01 に .gdi が無ければ GDI を飛ばして WARN、代わりに .cdi の先頭 64 ブロックの CRC を出す（psmodel INFO、--gdi で照合）。新しい ELF の SHA-256 4cdeeaf3…15d3、フラッシュ 39,304 B。詳細は ag16k-b1-plan.md §5.1。実機では未実行。信頼度：推測（実機未確認）。Opus の検証：ホストテストとビルドだけ。
- 関連: `docs/research/ag16k-b1-plan.md`（N10 の測り方、手順、psmodel の判定、未確認の点）、`mcu/netgd/src/b1.rs`、`common/psload/src/b1.rs`。

### R199 起動の段階 B4：製品の形のファーム（feature `b4`、電源投入から GDI を起動）（Opus）

- 担当：Opus（実装・ビルド・ホストテスト）。ブランチ build/netgd-b4（9478b018 から、push しない）。
- 問い：B3（ハーネス）で実機起動した道を、arm なしで電源投入から走る主ファームのビルドにする。v55p（fpga/v55p、CI run 46223541657）を SD の `NETGD.BIT` から読み、U3 の逃げ道を付ける。
- 結論：
  - 主ファームの ide.rs ではなく、**ハーネスの応答（E0b / E2 / E3 / B3）を主ファームの別の入口 `b4` に移植**した。ide.rs は 6.0 で未実行、REQ_MODE と 0x71 が純正の記録（U5・D-1 に反する、ide.rs:4827-4834）、細部が B3 と違う。答えは B3 と同じ純粋なプランナー `run6h::plan_h`（既定の語 0）。
  - バスは全部 SMC（v55p の推奨 2/8/16・2/16/24、代わりに B1 の T2）。g1gate_p のグループは 1 回だけ開け（1 / 4 / 5、最初の DMA で 2）、500 ms ごとの開け直しはなし。上限（時間・コマンド・DC_RSTn）なし。ホスト側の時間切れは完了なしで終え（BIOS が出し直す）、fault・R14・H16・core_run・グループ消失・書き込み不良・休止中の DMACKn / DMARQ・FIFO の増加・心拍 10 s では R14 を最初に放して止める。
  - 逃げ道：GPBR4（0x400E12A0）= `B4RN` / `B4FL` が残っている、ボタン PA20 を押したまま、カード / v55p / PS / GDI の不備 → 何も駆動しない。フォルダは GPBR5（0x400E12A4）= 0xB40000NN、なければビルド時の `NETGD_B4_DIR`、なければ 01。
  - PS は `psload::b4::load_keep`（`load_measure` の手順 1〜2 と同じピンの呼び出し、nCONFIG を放したまま。ホストテストで比較）。
  - フラッシュ 47,048 B。ELF `tools/pinfind/out/b4v0.elf`（フォルダ 12、sha256 e09bbd4b…a729）、`b4v0-t2.elf`（417bd4ba…）、`b4v0-d01.elf`（c874f6c9…）。コミットしない。
  - MIL-CD（CDI）は未対応（`.GDI` のないフォルダは esc=9）。
- 根拠：`mcu/netgd/src/b4*.rs`、`common/psload/src/b4.rs`、`cargo test`（psload 全部、`tests/b4.rs` 9 件、`tests/sweep10.rs` の load_keep 2 件）、`python -m unittest tests.test_psmodel`（191 件、B4 6 件）、ELF のシンボル表に SD の書き込み関数がない。v55p の数値は CI の成果物（H:\OpenGDEmu-ep2c5\out-ci\v55p-run1）から長さ・cksum・CRC-32・header bits・ff tail だけを計算（README §4 の cksum と一致）。
- 信頼度：推測（実機未確認）。Opus の検証：ホストテストとビルドだけ。書き込み前に Sonnet のレビューが要る。
- ユーザーに決めてほしいこと：カードの `NETGD.BIT` を v55p に差し替えるか（今は v55s）、GPBR4 の印の扱い、GDI のないフォルダでドライブを出すか、既定フォルダ、SMC の既定（ag16k-b4-plan.md §11）。
- 関連: `docs/research/ag16k-b4-plan.md`、`tools/pinfind/psmodel.py --b4`。

### R200 B6 の無音：CD-DA のシリアル形式を実機で順に試す v55q と b6v4（Fable）

- 担当：Fable（調査・FPGA・ファーム・シミュレーション・ローカルの Quartus ビルド）。ブランチ build/netgd-b4（b445ee26 の上、push しない）。実機は未確認。
- 問い：実機 b6v3（tools/pinfind/out/b6-4-rtt.txt）で、BIOS の起動音は鳴る（CDCLK は届いている）、再生中は 5 本とも FPGA のパッドで動き SDAT にデータが出ている、uf=0、位置・一時停止・再開は正しい。それでも cdtest と BIOS の CD プレーヤーは無音。AICA が待っている形式は何か。
- 調べたこと：
  - v55p の直列化（`hw/cdda.py`）は iceGDROM の `fpga/source/cdda/digital_sound_output.v` と同じ（ソースを取得して 1 ビットずつ照合）：BCK 2.8224 MHz、64 BCK / フレーム、LRCK High = 左、各半分は 0 × 16 + サンプル 16（MSB から、右詰め）、BCK の立ち下がりで変化。
  - iceGDROM は EMPH のピンを持たない（top.v / top.pcf）。v55p は Low に駆動する。6.0 の基板は EMPH にプルアップがある（ag16k-ps-runs-20261124.md）。
  - iceGDROM の CDDA が実機で鳴ったとはっきり書いた記述は見つからなかった（作者のページ mc.pp.se/dc/gdromemu.html は「音声トラックの再生に使う」まで）。AICA の外部入力（EXTS）やドライブの DSP の直列形式を書いた公開資料も見つからなかった（Web 検索 2 回、flycast は EXTS を 16 ビットの値として扱うだけで直列の形式は持たない）。
  - このコアの CDDA が実機で鳴った記録はリポジトリにない（R169 の RETIMING の件はゲートシミュレーション）。
  - 音声のボール E1 / A3 / B3 / F3 / D8 は v5.5（T144）のピン表をパッド番号で写したもの。実機で確かめたのは CDCLK だけ。
- 結論：机上では決められない。形式 4 種・LRCK と SCK の極性・ビット順・EMPH のレベル・4 本のボールの並び 24 通りを、ファームから切り替えられるようにして 1 回の実機で順に試す。
  - **v55q**（`fpga/v55q-ep2c5/`、README に全部）：コアに slot 33（CDDA_FMT、docs/AddressMapMCU.md）。0 = v55p と同じ。g1gate_p.v は v55p のまま（グループ 6・R14・DC_RSTn・H16・衝突の見張り）。最上位の違いは `core_oe` の音声 4 本をコアの `io_DC_AUDIO_OE` にしただけ（EMPH の Hi-Z 用）。
  - ローカルの Quartus II 13.0 SP1（C:\altera\13.0sp1、昇格なしでインストール）で `quartus_sh --flow compile v55q`：4,139 / 4,608 LE（90 %）、レジスタ 2,323、メモリ 102,400 bit、Slow setup CLK_48_MHz +0.578 ns、入出力の max_delay +3.046 ns、hold +0.499 ns、タイミング違反なし。Critical Warning は v55p と同じ 1 件（CDDA の FIFO の MIF の深さ）。`ep2c5gate.py --v55g --table ep2c5_v55s.csv` PASS、.pin は v55p と同じ。
  - `out/v55q/NETGD.BIT`（= v55q.rbf、コミットしない）：82,944 B、sha256 `dc17807bf8ce12f6e67fe461370ca80648a91712705999e662a9cdbe1c65e23b`、cksum 1706807244、CRC-32 0xFF75FF24、header bits 663,552、ff tail 82,897。レポートは tools/pinfind/out/v55q-local/。
  - **b6v4**：`psload::b4::IMAGE` を v55q に（v55p のカードでは esc、何も駆動しない）。起動時と CD_PLAY で slot 33 を書き、再生した音の量で 4 s ごとに `psload::cdda::FMT_TABLE`（84 段、336 s で一周）を進める。一時停止中は進まない。新しい CD_PLAY で段 0（`NETGD_B6_FMT_START`）に戻る。`PF b4 au fmt step= code= rb= ok= why= played_s= fad= t=`。記録の P_PROG の bit 15:9 に段 + 1（127 = 固定）。`psmodel.py --b4-prev` が段と形式を表示する。ビルド時の `NETGD_B6_FMT=0xNNNN` で固定、`NETGD_B6_FMT_START=N` で開始の段。
  - 段の並び（秒は CD_PLAY からの再生時間）：0〜31 s 今のボールでディスクの音（0 v55p の右詰め、4 左詰め、8 I2S（LRCK Low = 左）、12 I2S（High = 左）、16 左詰め + LRCK 反転、20 16 ビット枠、24 16 ビット枠 + LRCK 反転、28 右詰め + LRCK 反転）、32〜63 s 同じ 8 つを SCK 反転で、64〜79 s FPGA のテスト音（441 Hz 矩形波。右詰め・左詰め・I2S・16 ビット枠）、80〜95 s LSB から（同じ 4 形式、ディスクの音）、96〜111 s EMPH High（右詰め・左詰め）と EMPH Hi-Z（同）、112〜191 s テスト音で SCK / SDAT / LRCK のボールの入れ替え 5 通り × 4 形式、192〜335 s テスト音で EMPH のボールも含む入れ替え 18 通り × 右詰め・左詰め。表の全部は `cargo test --test cdda -- --nocapture fmt_table_print`。
  - ELF `tools/pinfind/out/b6v4-d01q.elf`（`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=600 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`、b6v3-d01q と同じ環境）：sha256 は報告とコミットのメッセージに書く。フラッシュ 71,316 B。コミットしない。
- 根拠：`fpga/amaranth/test_cdda.py`（8 件：既定で v55p と同じ、32 形式、SCK の数、24 通りの並びと EMPH、テスト音、slot 33 の読み書き）、`test.py` 44 / `test_fifo.py` 10 / `test_timing.py` 27 / `test_top.py` 6 件、`fpga/v55q-ep2c5/tb/tb_v55q.v`（Icarus、実コア、SMC 推奨値ときつい値で TB PASS。`core_oe` を定数に戻す変異は FAIL）、`-DLONG`（3 s、コアは stub）はこの項目を書いた時点で実行中（結果は次の項目か報告に書く）、`cargo test`（psload 全部。`tests/cdda.rs` に表の形・時計、`tests/b4.rs` に記録のビットと画像ファイルの照合）、`python -m unittest tests.test_psmodel`（194 件）。
- 危険と未確認：
  - テスト音は −12 dBFS の矩形波。テレビの音量に注意。
  - ボールを入れ替える段（112 s 以降）は、4 本のどれかが実は本体側から駆動されている線だと衝突の見張りが fault にし、サービスが止まる（R14 を放す。記録に残る）。v55p のボール表どおりなら何も起きない。
  - 曲が 336 s より短く、アプリが CD_PLAY を出し直すと段 0 に戻る。後ろの段は `NETGD_B6_FMT_START` のビルドで試す。
  - slot 33 のビットは 48 MHz 側から音声側へ同期化なしで渡す（切り替えの前後 1〜2 フレームは乱れうる）。
  - Windows 版の Quartus のビルドは CI（Linux）と配置が同じとは限らない。タイミングとゲートは通っている。
- 信頼度：シミュレーション・ビルド・ホストテストは確認済み。実機は未確認。書き込み前のレビュー（Sonnet）はまだ。
- 関連：`fpga/v55q-ep2c5/README.md`、`fpga/amaranth/hw/cdda.py`、`common/psload/src/cdda.rs`（`FMT_*`）、`mcu/netgd/src/b4_cdda.rs`、docs/AddressMapMCU.md（slot 33）。

### R201 B6 の結果：CD-DA が実機で鳴った（v55q、slot 33 = 0x0500）。b6v5 で既定にし、RTT の止まりを直す（Opus）

- 担当：Opus（ファーム・ホストテスト・ビルド・文書）。ブランチ build/netgd-b4（29c5d1c3 の上、push しない）。実機には触れていない（probe-rs なし）。
- 実機の結果（2026-12-02、ユーザー）：v55q（`out/v55q/NETGD.BIT`、sha256 dc17807b…e23b、SD に入れた）と `NETGD_B6_FMT=0x0500` のファーム（`tools/pinfind/out/b6v4p0500-d01q.elf`）で、テスト音（440 / 660 Hz）のトラックがきれいに鳴った。それまでの形式（元のボールの並び）はどれも無音。詳しくは ag16k-ps-runs-20261124.md §45。
- 原因（実機で確かめたこと）：
  - CDCLK は立ち上げから出す（b6v2、AICA のマスタークロック）。グループ 6 を立ち上げで有効にするのは **U-B6-2**（ユーザー承認済み）。
  - SCK と SDAT のボールが v5.5（T144）のピン表と逆：SCK の名のボール（A3）に SDAT、SDAT の名のボール（B3）に SCK を出すと鳴る。形式は v55p のまま（右詰め 16 / 32、MSB から、反転なし）、EMPH は Low。
- 確かめていないこと：A3 / B3 の導通（鳴ったことからの推定）。LRCK の左右の向き。**EMPH（D8）は不明**（Low で鳴っただけ）。ゲームの CD-DA、一時停止・再開・繰り返しを耳で。
- ピン表の訂正：`fpga/v55q-ep2c5/README.md`、`docs/AddressMapMCU.md`（slot 33）、`docs/PCB.md`（v5.5 の表は変えず、6.0 の注を足した）。`g1gate_p.v`・`v55q.qsf` の信号名（A3 = SCK、B3 = SDAT）は v5.5 の表のまま（ビットストリームを作り直さないので変えていない）。
- b6v5（ファーム）：
  - `psload::cdda::FMT_DEFAULT`（= `fmt_order([SDAT, SCK, LRCK, EMPH]) | FMT_RJ` = 0x0500、コンパイル時に確認）と `fmt_code(pin, sweep, idx)`。製品と普通の試験ビルドは立ち上げと毎回の CD_PLAY で 0x0500 を書き、途中で変えない。b6v4 の順に試す仕組み（`FMT_TABLE`、`NETGD_B6_FMT_START`、`NETGD_B6_FMT_CONT`、`NETGD_B6_LOOP`）は `NETGD_B6_SWEEP=1` のビルドだけ（無しでそれらを設定するとコンパイルエラー）。`NETGD_B6_FMT` は今までどおりすべてに優先。記録の P_PROG の 127 と `pin=` は「固定（順に試さない）」の意味になった。
  - RTT：probe-rs は attach で defmt-rtt の上りチャネル 0 の flags を 2（BlockIfFull）にし、detach でそのまま残す。defmt-rtt 0.4.1 は flags が 2 のとき「ホストあり」とみなして 4 KB のバッファの空きを待つので、detach の後はバッファが一杯になった最初のログで永久に止まる（B6 の実機の試験が止まった）。`mcu/netgd/src/rtt.rs` の `nonblock()` が defmt-rtt の `_SEGGER_RTT`（`#[no_mangle]`、`repr(C)`、0.4.1 の配置をコンパイル時に確認）の flags の下位 2 ビットを 2 から 1（NoBlockTrim、defmt-rtt の初期値）に戻す。呼ぶのは SysTick（`b4.rs` `on_tick`、1 ms ごと）とパニックの表示の前（割り込み禁止の後）。`write_all` はブロックするかを呼び出しごとに決めるので、ログの呼び出しの間で戻せば足りる。代わりに、probe が付いていてもファームは待たない：ホストが 4 KB 以上遅れると、読まれていないフレームが上書きされる（デコードが乱れる）。B4 / B6 のログはそれよりずっと少ない。
  - ELF（コミットしない）：`tools/pinfind/out/b6v5-d01q.elf`（`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=600 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`）、`tools/pinfind/out/b6v5-d01.elf`（同じで `NETGD_B4_AUTOQ_S` なし、製品）。sha256 は報告とコミットのメッセージに書く。
- 根拠：`cargo test`（psload 全部、`tests/cdda.rs` の `fmt_default_b6v5`）、`python -m unittest`（tools/pinfind、0x0500 の表示と Rust 側の値の照合）、`NETGD_B6_SWEEP=1`（+ FMT_CONT / LOOP / FMT_START）と `NETGD_B6_FMT` のビルドが通り、SWEEP なしの FMT_CONT と `NETGD_B6_SWEEP=yes` がコンパイルエラーになること、ELF の `on_tick` が `_SEGGER_RTT` を参照していること。
- 信頼度：0x0500 で鳴ったことは実機で確認済み（b6v4p0500）。b6v5 そのものと RTT の修正は実機未確認（ホストテストとビルドだけ）。書き込み前のレビュー（Sonnet）はまだ。
- 次にやること（任意）：ボールの入れ替えを FPGA の最上位（v55q.v のボールの割り当て、または g1gate_p の表）で直し、slot 33 の既定を 0 に戻せるビットストリームを作る（今は作らない）。

### R202 ab=5（`AB_MODE`）の原因：ホストが動かしているレジスタを全ビット一致で読んでいた。b6v6 で直す（Opus）

- 担当：Opus（調査・ファーム・ホストテスト・ビルド・文書）。ブランチ build/netgd-b4（c0489c8d の上、push しない）。実機には触れていない（probe-rs なし）。
- 問い：ab=5（「モード切替の読み返し違い」）はどこで、なぜ起きるのか。自動静止（ab 18）の時に止まるのか。
- 証拠（確認済み）：`tools/pinfind/out` の記録をすべて `psmodel --b4-prev` で読んだ。
  - ab=5 は **1 回だけ**：b4-11-flash（実行 64、b4v4b-d01、2026-11-30）。90.4 s、記録の理由は「stop」（自動静止ではない）、コマンド 103（最後は GET_SCD 0x40 = PIO データ入力）、DC_RSTn・SRST 0。B5 より前なので P_MODEERR（場所）はない。
  - B5 以降の記録（b5-1〜b5-10、b6-3〜b6-13 の flash / ram）と b6-1〜b6-13 の RTT に ab=5 はない。終わりのある記録はどれも ab=18（自動静止）、ほかは途中で切れた回か逃げ道。
  - 自動静止の道でも止まる道でもモードは切り替えない：`stop()` / `end()` は `fpga_off()`（R14 を先に放し、`bus::quiesce` は PA26 を下げるだけで読み返さない）。ab は止まる前に `run_inner` が返した値。実行 64 の 90.4 s は、最後の CD_READ（49.6 s）から 90 s の自動静止（139.6 s 以降）とも、サービス開始（1.2 s）+ 90 s（91.2 s）とも合わない。
- 原因（コードで確認、実機では未確認）：`AB_MODE` は `to_wrap` / `to_core` だけでなく、`crd` / `wrd` / `wlive` の「2 回続けて一致しない」も同じ番号。`to_wrap` / `to_core` が読むのは定数（g1gate_p の ID / VERSION は組み合わせ回路の定数、0xC0DE も定数）で、競合はない。問題は `crd` が**ホストが動かしている語を全 16 ビットの一致で読む**こと：
  - slot 24（`SL_HOSTRD`）= 前の Command 書き込みからの Status 読み回数（下位）| **AltStatus 読み回数（上位）**。ホストは BSY / INTRQ を待つ間 AltStatus を回し読みするので、上位バイトは SMC の 2 回の読み（250 ns 間隔）の間に変わりうる。ファームが使うのは下位バイトだけ（`& 0xFF`）なのに、`post()`・`data_in`・`data_out`・`xchg`・DMA の終わりで全ビット一致を求めていた。
  - slot 10（読み FIFO の語数）を PIO データ入力の引き取り待ち（`while crd(SL_RLVL) != 0`）で、slot 11（書き FIFO）を SET_MODE のデータ待ち（`lvl2`）で全ビット一致で読んでいた。ホストが 1 語読む / 書くごとに変わる。DMA ではすでに `level()`（一致しなければ読み直す、止めない）にしていた。
  - ホストの 1 回の読みが SMC の読み 1 回より速ければ、何回読み直しても一致しない（B5 の 5 → 17 回では直らない）。実行 64 は GDmenu の GET_SCD（PIO）の繰り返しの最中。
- 直したこと（b6v6、ファームだけ。ビットストリームは v55q のまま）：
  - `psload::b4::agree_by`（読みの一致の論理、ファームとホストテストで共通）、`crd_mask`（slot 24 は下位バイトだけ、slot 25 は 1 回読み、他は全ビット）、`crd_is_level`（slot 10 / 11 / CD-DA の 30）、`modeerr_soft`、`MS_SOFT = 7`。
  - `b4_bus::crd` は `crd_mask` で比べる。`crd_live`：FIFO の語数を待ちのループで読む。一致しなければ None（止めない、読み直す）、P_MODEERR に `MS_SOFT | slot << 8 | 回数 << 16` を数える（ab 5 の場所 1〜6 と HardFault の PC は上書きしない）。
  - `b4_srv`：PIO データ入力の引き取り待ちと SET_MODE のデータ待ちを `crd_live` に。止め方（R14 を先に放す）、g1gate_p の監視、逃げ道（何も駆動しない）、ガードの許可リストは変えていない。
  - psmodel：`decode_b4_modeerr`（slot の名前つき、`MS_SOFT` の表示）、ab 5 の説明を「読みが一致しない、またはモード切替の読み返し違い」に。
- 根拠：`cargo test`（psload 全部、`tests/b4.rs` の b6v6_* 5 本：AltStatus の回し読みで全ビットの一致が 5 回でも 17 回でも失敗し、下位バイトのマスクでは最初の 2 回で通る／引き取り中の語数は厳密な読みでは失敗し、読み直しのループは 0 で終わる／記録の数え方）、`python -m unittest discover -s tests`（tools/pinfind、209 本 OK、skip 25）。
- ELF（コミットしない）：`tools/pinfind/out/b6v6-d01q.elf`（`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=120 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`、sha256 a9489dad73a47f0079c94207983155e5019dae7196b1b4a813e23a9f1a264089、1,317,316 B、2 回のビルドで同じ）、`tools/pinfind/out/b6v6-d01.elf`（`NETGD_B4_AUTOQ_S` なし、製品、sha256 b17725d1af5c28dd5b98c7bf624d8540e6f6b263c9e926487503191894a4820d、1,315,252 B）。
- 信頼度：ab=5 の HW の例は 1 回（場所の記録なし）なので、原因は**推測**（コードと FPGA のソースで成り立つことは確認済み）。実機での確認方法は ag16k-ps-runs §46。
- 書き込み前のレビュー（Sonnet）はまだ。

### R203 v55r：SCK / SDAT のボールを FPGA の最上位で直し、b6v7 で slot 33 の既定を 0 に戻す。CD-DA の語数の読みと ab 5 の場所も（Opus）

- 担当：Opus（FPGA・ローカルの Quartus・シミュレーション・ファーム・ホストテスト・文書）。ブランチ build/netgd-b4（b5d84e29 の上、push しない）。実機には触れていない。
- **v55r**（`fpga/v55r-ep2c5/`）：v55q.v の `core_oe` / `core_val` で g1gate のボール 20（A3）と 21（B3）の入力を入れ替えただけ（A3 ← コアの SDAT、B3 ← コアの SCK。値と出力許可）。`pad_in` はボールごとのまま（衝突の見張りは各ボールの自分の値と比べる）。g1gate_p.v は `cmp` で v55q と同一、qsf はボール・IO 規格・プルアップ・バスホールド・駆動の強さを変えていない（名前と注だけ）。コア（`fpga/amaranth/out/OpenGDEMUCore.v`）は v55q と同じ（作り直して同一）。slot 33 の選択（bit 15:8）は v55r の並びに対するもの。
  - Quartus II 13.0 SP1（ローカル）：4,175 / 4,608 LE（91 %）、レジスタ 2,323、メモリ 102,400 bit。Slow setup CLK_48_MHz +0.792 ns、n/a +3.584 ns、CLK_11 +75.282 ns、Slow hold +0.499 ns、Fast hold +0.215 ns、違反なし。Critical Warning は v55q と同じ 1 件（CDDA の FIFO の MIF の深さ）。`ep2c5gate.py --v55g --table ep2c5_v55s.csv` PASS。`.pin` は v55q と `CHIP "v55r"` の 1 行以外同じ。レポートは tools/pinfind/out/v55r-local/。
  - `out/v55r/NETGD.BIT`（コミットしない）：82,818 B、sha256 `e44dc0bb489e6d0c59668bd3119884772033db0b8096792c9089548b23caca83`、cksum 373,157,603、CRC-32 0xBD73A0C7、header bits 662,544、ff tail 82,771（v55q より 126 B 短い。この EP2C5 の rbf は圧縮で長さが変わる）。
- **b6v7**（ファーム）：
  - `psload::b4::IMAGE` / `IMAGE_CRC32` を v55r に。g1gate_p の VERSION は 0x0002 のままなので、v55q と v55r を見分けるのはこの照合（v55q のカードでは esc）。
  - `psload::cdda::FMT_DEFAULT` = 0（`fmt_order([SCK, SDAT, LRCK, EMPH])`、コンパイル時に確認）、`FMT_V55Q` = 0x0500（b6v5 / b6v6 の既定、記録用）。`NETGD_B6_FMT`・`NETGD_B6_SWEEP` はそのまま。
  - (a) CD-DA の FIFO の語数（slot 30）：`b4_cdda::level` を `psload::cdda::level_read`（`crd_live` を `LEVEL_ROUNDS` = 4 回、一致しなければ `MS_SOFT` を数えて読み直し、最後にだけ従来の `crd`）に。
  - (b) 原因の記録のなかった ab=5：`health_p` の ST_WRAP（4 か所の呼び出しを `health_ck` に。`MS_ST_WRAP` = 8、wrapper 0x02 の値）、`up()` の ID の確認（`up_id_check`、`MS_UP_ID` = 9、slot 0x8c / 0x00 / 0x80 の最初に違ったもの）、`up()` の起動後の Status 待ち（`up_ready_modeerr`、`MS_UP_READY` = 10、slot 0x01）。`b4_bus::mode_err_word` が P_MODEERR に書く。psmodel の `decode_b4_modeerr` が名前で表示する（site 8 は wrapper のアドレス）。
  - ELF（コミットしない）：`tools/pinfind/out/b6v7-d01q.elf`（`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=600 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`、`cargo clean -p netgd --release` の後、sha256 71ff5516ef72d2ac1a65d8acc935c4e0f38d0984d7945f4da9d4324ddc931e9b、1,322,400 B、2 回のビルドで同じ）、`tools/pinfind/out/b6v7-d01.elf`（`NETGD_B4_AUTOQ_S` なし、製品、sha256 0e5c6a3ead9a84e41d86d52bf3373d698f80fb60cf6b75f497f02ecee4db544f、1,320,328 B）。
- 根拠：
  - `fpga/amaranth/test_cdda.py` 9 件（新しい `cdda_board_v55r`：6.0 の基板の配線の受信モデルで、v55r + 0 と v55q + 0x0500 は 64 SCK / フレームでサンプルが戻り、v55r + 0x0500 と v55q + 0 は AICA の SCK がデータ）、test.py 44 / test_fifo.py 10 / test_timing.py 27 / test_top.py 6 件は変更なしで PASS。
  - `fpga/v55r-ep2c5/tb/tb_v55r.v`（Icarus、WSL、実コア）：SMC 推奨値ときつい値（1/6/12、2/12/18）で TB PASS。v55q.v（入れ替えなし）をかけると FAIL 7 行（変異の確認）。`-DLONG`（3 s、コアは stub）も TB PASS（約 50 分）。
  - `cargo test`（psload 全部、289 件。`tests/b4.rs` の b6v7_* 2 本と `image_is_not_v55q`、`image_file_matches_when_present` は out/v55r/NETGD.BIT と照合、`tests/cdda.rs` の `fmt_default_b6v7`）、`python -m unittest discover -s tools/pinfind/tests`（210 本 OK、skip 25）。
- 戻し方：v55q（SD に `NETGD.V5Q` として残す）+ b6v6。手順は ag16k-ps-runs §47。
- 信頼度：ビルド・シミュレーション・ホストテストは確認済み。**v55r と b6v7 は実機未確認**（A3 / B3 の配線は §45 の音からの推定のまま）。書き込み前のレビュー（Sonnet）はまだ。

### R204 B7：純正 5.20 との差の一覧と計画、b7v0（窓の CMD18、待機中の REQ_STAT / GET_SCD）（Opus）

- 担当：Opus。問い：実用（市販ゲーム）に向けて、NetGD（b6v7）は純正 GDEMU 5.20 と何が違うか、どれから直すか。
- 結論：`docs/research/ag16k-b7-plan.md`。価値の順に (1) 読み込みの速さ（純正 2,279 KiB/s・R124 に対し、1ST_READ 99 セクタ 469 ms ≈ 430 KB/s・runs §41.1）、(2) 応答中のボタン（純正は次のイメージ、NetGD は止まる）、(3) 切替の窓と UA、(4) GDEMU.ini・`reset_goto`（B4 は読まない）、(5) 断片化（32 領域）・フォルダの桁数・GDI の名前、(6) CD_READ の変種、(7) 常駐部（= 0x80000 の復旧・更新部、R60・R79・R83。B4 は単独で 0x80000）ほか。
- b7v0（実装）：
  - `psload::b7`：`gather`（ブロック境界なら行き先へ直接、そうでなければ 5 ブロックのスクラッチ経由。読みは 1 つの連続領域の中、最大 64 ブロック）、`sectors_per_gather`（2048 B のトラックはまとめて、2352 / 2336 B は 1 セクタずつ）。
  - `b4_card.rs`：窓を `gather` で読む（2 ブロック以上は `hsmci::read_blocks_dma_raw` = CMD18、DMAC チャネル 1）。失敗したら CMD17 の道で読み直し、`PF b4 sdm` に数える。`NETGD_B7_SD=17` で以前の道。窓とスクラッチは 4 B 境界、SRAM1 13,060 → 15,108 B。
  - `cdda.rs` `reply_c` / `stat_head`：待機中も GET_SCD はヘッドの Q、REQ_STAT のバイト 2〜4 はヘッドの規則（`discimg::atapi` と一致、R130・R172〜R179）。`run6h.rs` `rd`：5/21/00・5/64/00 で拒否した CD_READ もヘッドを開始 FAD に（R172）。
- 根拠：`cargo test`（psload）296 件（新規 `tests/b7.rs` 7 件、`tests/cdda.rs` の待機中の照合）、`tools/pinfind` unittest 210 件（skip 25）。ELF `tools/pinfind/out/b7v0-d01q.elf`（コミットしない、`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=600 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`、v55r を期待）。
- 実機の確かめ方：ag16k-b7-plan.md §3.4（GDmenu → gd_b0hello の 1ST_READ の時間と CRC、`PF b4 sdm fallback=0`）。
- 信頼度：ホストテストとビルドは確認済み。**実機未確認**（6.0 の基板で CMD18 を使うのは初めて）。

### R205 b7v1：HD 領域の 2352 B 読みの遅さ（CMD18 を 1 セクタずつ）、まとめ読みとガード、ホストが打ち切った読みの後の NOP（Opus）

- 担当：Opus。問い：b7v0 の実機（2026-12-02、b7-1、MvC2 の GDI、track03 = 2352 B Mode 1、LBA 45000）でオープニングの後に止まった理由と直し方（b6v7 は同じゲームが動く）。
- 実機の事実（`tools/pinfind/out/b7-1-flash.txt` / `b7-1-rtt.txt`）：DMA 読み 51 回中 50 回完了、最後は FAD 478295 × 25。最後の CD_READ 2 本が +3.01 s / +2.88 s、2 本目はホストが打ち切り（DMA read ended）、その 86 ms 後の ATA NOP feat=1 に GOOD（GDI の auto）を返し、以後コマンドなし。`PF b4 sdm nrd=4903 nsec=4903 fallback=0`（2352 B のセクタ 1 つに CMD18 1 本、失敗 0）。25 セクタで約 3 s ≒ **1 セクタ約 120 ms**（b6v7 の CMD17：約 4.7 ms/セクタ、§41.1）。
- 原因の調べ（コード）：`hsmci::read_blocks_dma_raw` に固定の待ち（delay・タイマ）は無い。待ちはどれも完了フラグのポーリング（NOTBUSY・DMAC ch1・XFRDONE・CMD12 の CMDRDY）で、上限は 10M / 50M 回（1 回 10 サイクル以上 ≒ 1 s / 5 s 以上）。上限に達すればエラーになり `fallback` に数えるが 0 なので、**120 ms はハードの完了（カードか HSMCI）を正常に待った時間**。CMD17 の道との違いは CMD18 + CMD12（R1b のビジー、BCNT の後もカードが送り続ける間の RDPROOF のクロック停止）だけ。ファーム側で桁の合う定数は DTOR（15 × 1,048,576 MCK = 96 MHz で 164 ms）くらいだが、データのタイムアウトなら DTOE でエラーになるはずで、確定できない。GDmenu の 1ST_READ（292 セクタ、2352 B 相当で 1 セクタ 1 本）は 4.7 s 以内（≤ 16 ms/セクタ）だったので、常に遅いわけではない（位置かカードの状態による）。6.0 の基板で CMD18 を使ったのは b7v0 が初めて。**どの待ちかは未確定**、次の実機で `PF b4 sdt` の `ph_max` が決める。
- b7v1（実装）：
  - `psload::b7`：`raw_blocks` / `raw_fit` / `gather_sectors`。2352 / 2336 B のセクタを、窓の空き（行き先のスロットから窓の終わりまで）に生のまま 1 本の CMD18 で読み、各セクタの 2048 B を前へ詰める（元は常に行き先と後のセクタの行き先より後ろなので、順に in place で安全）。空の窓（5 セクタ、20 ブロック）なら 4 セクタ（19 ブロック以下）+ 1 セクタ（スクラッチ経由）= **CMD18 2 本 / 5 セクタ**（b7v0 は 5 本）。連続領域・`MAX_RUN_BLOCKS` を越えない。2048 B のトラックは今までどおり 1 本。
  - ガード（既定 `NETGD_B7_SD` なし = auto）：gather ごとに DWT で時間を測り、`b7::gather_slow`（4 ms + 4 ms × セクタ数 を超える、= CMD17 より速くない）か失敗なら、**電源を切るまで CMD17（b6v7 の道）に切り替える**。`error` の `PF b4 sdm slow fad k nrd us ph=[…]` を 1 回出す。`NETGD_B7_SD=18` はガードなし（CMD18 だけを測る）、`=17` は CMD17 だけ。
  - 計測：`hsmci::RB_PHASE`（最後の CMD18 の各段のサイクル：前の NOTBUSY・データ（DMAC）・XFRDONE・CMD12 の応答）。`PF b4 sdt g g_us g_max g_max_k trips ph_max=[4 段の最悪 us] s17 s17_us s17_max`（`PF b4 sum` の後）。
  - NOP：`psload::b4::nop_abrt_now`。auto で、**直前の DMA 読みがホスト側の理由で完了なしに終わった（RES_HOST / START / STALL / LONG / FIFO）後の NOP は GDI でも ABRT**（パケットが来たら忘れる、`PF b4 nop abrt: after a host-ended read` を出す）。根拠：b7-1 で GOOD の後にホストが黙った。f0-bios-trace §10.2 の 5（MIL-CD の打ち切りの NOP に GOOD を返すと BIOS の待ちのループで止まり、ABRT なら進む）と同じ形。flycast の GD-ROM はどの NOP にも ABRT。GDI に GOOD としたのは「GD の起動の道で NOP が来ない」ことだけが理由で、GDI で NOP に GOOD が効いた例は無い。`NETGD_B4_NOP=good` のビルドは GOOD のまま。旧 `ide.rs` の「ABRT だと BIOS がくり返す」は v5.5 の未確認のメモ。
- 期待：まとめ読みでも 1 本あたりの固定費が b7-1 の 120 ms なら 5 セクタ 240 ms でガードが 1 回目で切れ、以後 CMD17（約 4 ms/セクタ、b6v7 と同じ）。1 本が数 ms なら 2352 B で約 1〜2 ms/セクタ（12 MHz 4 ビットで 19 ブロック ≈ 1.6 ms + 固定費、見積もり、未測定）。
- 根拠：`cargo test`（psload）302 件（`tests/b7.rs` に 6 件：`raw_blocks_and_fit`、`raw_window_loads_are_exact_and_batched`（Mode 1 2352 の全オフセット × 窓の状態、Mode 2 2352・2336・2048 の CDI 風のずれ）、`raw_window_loads_fragmented`、`raw_window_errors`、`guard_budget`、`nop_after_a_host_ended_read`）、`tools/pinfind` unittest 210 件（skip 25）。ELF `tools/pinfind/out/b7v1-d01q.elf`（コミットしない、`cargo clean -p netgd --release` の後、`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=600 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`、sha256 1f08499741ca164f0e5e216eb6e72a73d1fda950a5b38e2db8aad7fd9c1eb569、1,386,512 B、2 回のビルドで同じ、ロード 74,744 B（b7v0 73,380 B））。
- 実機で見るもの：MvC2 で止まらないこと。RTT の `PF b4 sdm slow …`（出たらその `us` と `ph` の 4 つ：どの段で待ったか）、`PF b4 sdt`（`g_us / g` と `s17_us / s17`、`g_max`、`ph_max`、`trips`）、`PF b4 nop abrt`。読みがまた打ち切られても、NOP の後にコマンドが続くか（flash の last commands で NOP → ABRT、その後の TUR / CD_READ）。
- 信頼度：ホストテストとビルドは確認済み。**実機未確認**。120 ms の原因（どの待ちか）は未確定。

### R206 b7v2：NOP は auto で全ディスク ABRT、PIO の打ち切りも host_end、DMAC ch1 の待ちに上限、読みごとの SD 時間（Opus）

- 担当：Opus（Fable の b7v0 の止まりの独立デバッグを受けて）。
- R205 の訂正（Fable）：「CMD18 1 本で約 120 ms/セクタ」は読み違い。flash の trace の時間（`b4_srv.rs` `tr_dt`）は take から次の take までで、ホストが黙っている時間を含む。最後に打ち切られた読みは実際には約 86 ms で約 24 セクタを積んでいた。止まりの原因は、打ち切りの後の ATA NOP に GDI の auto が GOOD を返したこと（BIOS が待ちのループで止まる、f0-bios-trace §10.2）。b7v1 の「ホストが打ち切った DMA 読みの後の NOP は ABRT」が直し。
- NOP の規則の証拠（flash の記録を `psmodel --b4-prev` で全部読み直した）：
  - 実機で BIOS が送った NOP はどれも **feat 0x01 で CD_READ の直後**（読みの打ち切り）。ABRT を返した別々の起動 5 件（flash seq 5 / 6 / 7 / 21 / 28 = b5-2〜4、b5-5 / 8 / 9、b6-3、b6-14、b7-1 の after[0]、すべて GDmenu の CDI）は、どれもその後に TUR が続いた（NOP のくり返しはない。after[1] = TUR）。GOOD を返した 1 件（b7-1 の last[10]、MvC2 の GDI）だけが以後コマンドなし。
  - この 5 件の NOP はどれも**完了した**読み（GDmenu の 1ST_READ、FAD 181 × 292、res 0、292 セクタ）の直後のコマンドで、時間のある 4 件（seq 6 以降）では 3.3〜3.7 s 後（flycast §10.2 では同じ読みが途中で打ち切られていた）。つまり「読みがホスト側で終わったか」は NOP が打ち切りかどうかの目印にならない（b7v1 の規則では GDI のこの形に GOOD を返して止まりうる）。
  - GD の起動では実機で NOP が来ていない（b6-x の RTT の `PF b4 sum` c[5] は GDmenu の 1 回だけ、b7-1 は GDmenu の 1 + MvC2 の 1）。「GDI は GOOD で起動する」（B3 / B4）は GOOD が使われていない起動だった。
  - flycast の GD-ROM はどの NOP にも ABRT（それで GD も MIL-CD も起動する）。ATA でも NOP は ABRT で終わるコマンド。`ide.rs` の「ABRT だと BIOS が永久にくり返す」（v5.5、記録なし）は、上の 5 件の実機の記録と逆。
- 選んだ規則（いちばん小さく安全）：**`NETGD_B4_NOP=auto` は全ディスクで NOP に ABRT**（`psload::b4::nop_abrt_for(c, nop_def) = c.nop_abrt || nop_def != NOP_GOOD`、`plan_var_disc` から円盤の種類の引数を外した、`nop_abrt_now` は削除）。`NETGD_B4_NOP=good` で GOOD に戻せる。GPBR5 の `HOST_NOP_ABRT` は今まで通り。
- 実装：
  1. `b4_srv.rs`：NOP の答えは変数語のまま（打ち切りの判定はもう使わない）。NOP ごとに `PF b4 nop feat abrt after_host_end last_rd_ms` を出す。`host_end` は PIO の CD_READ がホスト側で終わったとき（`ND_DGONE` / `ND_DPOST` / `ND_NOREAD` / `ND_NODRAIN` / `ND_FIFO`）も立てる（今は診断だけ）。
  2. `embassy-atsam3/src/hsmci.rs`：`read_blocks_dma_raw`（旧 1106 行）と `read_block_dma_arm`（旧 924 行、同じ形）の `while dmac.chsr.ena1() {}` を `ch1_idle()`（10M 回で `abort_dma` してエラー）に。残る無制限の待ちは初期化の 74 クロック（`cmdrdy`、190 行）だけ。
  3. 読みごとの SD 時間：`PF b4 r` は以前から `w[13]` = `R_SD_US`（DMA の読みの SD の us）を持つ。`PF b4 x` の末尾に `sd_us=`（DMA と PIO の CD_READ）。`PF b4 sum` の後に `PF b4 sdl n= w=[…]`：最後の 6 本の CD_READ（DMA / PIO）を古い順に 4 語ずつ（FAD、セクタ数 | PIO << 15 | 終わり方（DMA は `RES_*`、PIO は `ND_*`、0 = 完了）<< 16、SD の us、読みの開始から終わりまでの us）。b7-1 の RTT は 4 KB のバッファで最後の 3 行しか残らなかったので、`sum` の近くに置いた。**flash の trace には入れない**：64 語がすべて割り当て済み（`FR_TR`〜`FR_CRC`、項目も 32 ビット全部使用）で、形を変えずに入る場所がない。
- 根拠：`cargo test`（psload）302 件（`tests/b7.rs` `nop_after_a_host_ended_read` を `nop_rule_cases` に置き換え：`nop_abrt_for` / `plan_var_disc` の auto・good・abrt・GPBR5、`plan_h` に通して GDI（MvC2 の形、track 3 Mode 1 2352）で DMA の CD_READ の後・読みが完了（ndone 1）・ホストが打ち切り（ndone 0）、CDI で読みなし、feat 0 / 1 のすべてで auto と abrt は ABRT 0x04 / 0x51、good は GOOD。`tests/b4.rs` `b5_variant_and_autoq` を新しい規則に）、`tools/pinfind` unittest 210 件（skip 25）。ELF `tools/pinfind/out/b7v2-d01q.elf`（コミットしない、`cargo clean -p netgd --release` の後、`NETGD_B4_DIR=01 NETGD_B4_AUTOQ_S=600 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`、sha256 e71038955c8663ab5f43c95d33636db760cdae98e1bab88b478390bd4221688d、1,391,080 B、2 回のビルドで同じ、ロード 75,420 B（b7v1 74,744 B））。
- 実機で見るもの：MvC2 で止まらないこと。GDmenu（CDI）の起動が今まで通り（NOP → ABRT → TUR）。`PF b4 nop`（`abrt=true`、`after_host_end`、`last_rd_ms`）、`PF b4 sdl`（打ち切られた読みの `sd_us` と `us`）、`PF b4 sdt`。
- 信頼度：ホストテストとビルドは確認済み。**実機未確認**。GD の起動で NOP が打ち切り以外の意味で来る例は記録にない（来たら ABRT。flycast と同じ）。
- 実機（2026-12-03、b7v2-d01q + v55r）：MvC2 が b7v0 で止まったオープニングのメニューの先まで進んだ（NOP はすべて ABRT）。RTT 25 s：`sdt g=9062 g_us=13.1 s trips=0`、エラーなし。453 セクタの読みで SD 0.32 s / 全体 1.54 s（SD は約 2 割）。製品 b7v2-d01 で GDmenu・ゲームとも問題なし。

### R207 b7v3：ボタンで次のディスク（純正の切替の窓と UA つき）、長押し 3 s で止める（Opus）

- 担当：Opus。計画は `ag16k-b7-plan.md` §2.2・§2.3。
- 振る舞い（既定、`NETGD_B7_BTN=switch`）：
  - **短く押す**（3 s 未満、離したとき）：応答中なら、今のフォルダの次の番号で `.GDI` / `.CDI` のあるフォルダへ（`h::gd_target(Gd::Next)`。無いフォルダは飛ばし、最後の次は 01。ほかに無ければ何もしない）。切替はコマンドの間だけ（ループの `pend` が無いとき。データ相の中では決してしない）。読み込めなかったら元のディスクに戻して窓なし（元も読めなければ空のドライブで窓）。CD-DA の再生は先に止める。
  - 切替のあとは純正の窓（`psload::b7sw::Sw`）：SECNR `0x06`（すぐ）→ `open_ms` 後 `0x00` → さらに `detect_ms` 後に形式 | 1（一時停止）。その間の TUR・REQ_STAT・GET_TOC・REQ_SES 0・CD_PLAY・CD_READ・GET_SCD は 2/3A/00 → 2/04/01、REQ_SES 1 以上は 5/24/00、ほかは通常。窓の後の最初の通常のコマンドに UA 6/28/00 を 1 回、そのあと READY。REQUEST SENSE / REQ_ERROR は窓を進めず UA も取らない、`0x52` は UA を残す（`discimg::atapi` のモデル・`ide.rs` `drive_not_ready` と同じ規則）。空のフォルダなら UA なしで 2/3A/00 のまま（SECNR 0x07）。窓の中の ATA DEVICE RESET は検出からやり直し（open なし、`detect_ms`）。窓の外の DEVICE RESET は今まで通り。Dreamcast のリセット（`health` で DC_RSTn の立ち下がりを見たとき）は窓を終わらせ、UA を残す。
  - 窓の長さ：B4 は GDEMU.ini を読まないので、キーが無いときの純正の 500 + 250 ms（R135）。`NETGD_B7_OPEN_MS` / `NETGD_B7_DETECT_MS` でビルド時に変えられる。
  - **長押し 3 s**（`b7sw::LONG_MS`、押している間に 1 回）：以前の止まり（`AB_QUIESCE`、R14 を放してから）。A-1 の逃げ道はそのまま。
  - `NETGD_B7_BTN=quiesce` でビルドすると以前のボタン（どの押しでも止まる）。
  - `52 82` / `52 81`（GDmenu）の道は変えていない。窓や UA が残っていれば `gdemu_switch` で消すだけ（1 行）。
- 実装：
  1. `common/psload/src/b7sw.rs`（新規、純粋）：`Sw`（`start` / `tick` / `gate` / `device_reset` / `cancel` / `clear` / `secnr_held`）、`not_ready_answer`・`advances`・`phase_at`・`done_secnr`、ボタンの `Press`（`b4::Btn` と同じ 10 ms・5 回の見張りで押し・離しを取り、`Ev::Short(ms)` / `Ev::Long(ms)`）、flash の `FR_BTN` の新しいビット（`fr_btn_sw`）。
  2. `mcu/netgd/src/b4_srv.rs`：`serve` の最初に `sw_gate`（窓の CHECK は `e::check` で作るので REQ_ERROR に同じセンスが出る）。ループで `sw_step`（相の変わり目で SECNR を書く。`secnr_check` の「lost」に数えない）、ボタンの切替 `btn_switch`。SECNR の下位バイトは `secnr_lo()`（窓の間は最後の tick の相の値）に統一（`secnr` / `secnr_now` / `xchg` / `devrst`）。
  3. `mcu/netgd/src/b4.rs`：`NETGD_B7_BTN`・`NETGD_B7_OPEN_MS`・`NETGD_B7_DETECT_MS`、`btn_ev`、`btn_sw_note`、起動時の `PF b4 b7 v3 btn= long_ms= open_ms= detect_ms=`。
  4. RTT：`PF b4 btn press ms= t= -> switch|long -> quiesce`、`PF b4 btn sw from= to= ok= empty= r= press_ms= rm_ms= t0= open_ms= detect_ms= ... secnr= final=`（`to=none` / `same` / `ok=false back=true` も）、`PF b4 btn win phase= t= dt= secnr=`、`PF b4 btn win done how= t= dt= medium= ua= secnr=`、`PF b4 btn win redetect`、切替のあと 12 個のコマンドの `PF b4 btn cmd dt= cmd= op= phase= gate= ua=`（gate = key << 16 | ASC << 8 | ASCQ、0 = 通常の答え）。
  5. flash の記録：`FR_BTN` のビット 10〜15 = この起動のボタン切替の回数（63 で止まる）、16〜22 = 最後の行き先のフォルダ、23 = 空で終わった。ビット 0〜9 は今まで通り（9 は止まりがボタン）。`psmodel.py` `decode_b4_flash` がこの欄を出す（古い記録は 0 で何も出ない）。`--b4` は `PF b4 b7` / `PF b4 btn` 行を表示。
- 根拠：`cargo test`（psload）319 件（新しい `tests/b7sw.rs` 17 件：相・ASC・SECNR を `discimg::atapi::swap_phase` / `not_ready_asc` / `swap_secnr` と 1 ms ごとに照合（500/250・150/150・600/300・0/250）、`not_ready_answer` と `advances_swap_window` を全 opcode で照合、10 ms ごとの TUR の並び 2/3A/00 → 2/04/01 → 750 ms で 6/28/00 → 760 ms で GOOD、空のフォルダは UA なし、センスの読みは窓を閉じない、`0x52` は UA を残す、DEVICE RESET の再検出は `device_reset_window` と同じ、押し 300 ms は離したときに 1 回の Short、5 s の押しは 3 s で 1 回の Long だけ、30 ms のチャタリングは無視、idle が low の基板）。`tools/pinfind` unittest 210 件（skip 25）。ELF（コミットしない、`cargo clean -p netgd --release` の後に `NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`）：`b7v3-d01q.elf`（`NETGD_B4_AUTOQ_S=600`、sha256 b1f3f17228232753fdd64e7633076f2a11a4e06c2edb7dd361fa34d39faa34cf）、`b7v3-d01.elf`（製品、sha256 5c7c589f481909109cccea12fa8e0c4304de3032a4de2d89d245e2ab041e2f0c）。flash の終わり 0x93368（b7v2 0x926BC、記録のページ 0x9FF00 より下）。
- 実機で見るもの：BIOS の CD プレーヤー（14 の音声 CD）でボタン → 15 へ、本体がディスクの入れ替えを見ること。GDmenu（01）からボタン → 02（dcload-ip）。`PF b4 btn` の並び、長押しで今まで通り止まること、GDmenu の起動と `52 82` が変わらないこと。
- 信頼度：ホストテストとビルドは確認済み。**実機未確認**。BIOS が窓の SECNR `0x06` をどう扱うか（純正では R144 で同じ値）、切替中のカードの読み（フォルダの走査とイメージの読み直し、`52 82` と同じ関数）がコマンドの待ちとして長すぎないかは実機で見る。
- 実機（2026-12-03、b7v3-d01q + v55r）：応答中のボタンは PA20 で読める（診断 `diag/btn-pa20`：押したまま電源投入で 4 段階とも Low 1000/1000、応答中に 4 回押して 01→02→03→04→05）。cdtest v2b（15）で押す → 16、音が止まり KOS が ERR_DISC_CHG（r=2）。BIOS の CD プレーヤー（15→16）：TUR/REQUEST SENSE の見張りに 2/3A/00 → 0.5 s で 2/04/01 → 0.75 s で UA 6/28/00、そのあと BIOS が REQ_MODE・0x70・0x71・TOC・IP.BIN を読み直し、**CD の絵柄が Crazy Taxi に替わった**。長押し 3 s で静止（ab 17）。GDmenu の画面では GDmenu がドライブを見ないので何も起きない。製品 b7v3-d01 で GDmenu・ゲームとも問題なし。

### R208 b7v4：GDEMU.ini を起動時に読む（`open_time`・`detect_time`・`reset_goto`）、Dreamcast のリセットで `reset_goto` に戻す（Opus）

- 担当：Opus。計画は `ag16k-b7-plan.md` §2.4（§2.3 の窓）。純正の振る舞いは自前の記録だけ（R119・R129・R135・R160）。
- 振る舞い（`psload::b7ini` の純粋な規則）：
  - **読み方**：NETGD.BIT の確認の後、ルートの `GDEMU.INI`（8.3 名。`GDEMU.ini` も同じ）を 1 回だけ読む。読み込みは最大 4,096 B（`READ_MAX`、FAT のクラスタを順にたどる。長い分は読まない）、行バッファ 160 B（長い行はその行だけ捨てる）。切った最後の途中の行は捨てる（`reset_goto=12` が 1 にならない）。解析は `gamecfg::ini`（どんな中身でも失敗しない。BOM・CR / LF / CRLF・Shift-JIS のコメント可）。知らないキーは数えて無視、数でない値は無視（ログ）、範囲外は寄せる（ログ）。**ファイルが無ければ b7v3 とまったく同じ**。
  - **窓の長さ**：ビルドの `NETGD_B7_OPEN_MS` / `NETGD_B7_DETECT_MS` ＞ GDEMU.ini の `open_time` / `detect_time` ＞ 純正のキーなしの値 500 / 250 ms（R135）。どれも 150〜5,000 ms に寄せる。キーは片方だけでもよい。ボタンの切替とリセットの切替に効く（`52 82` には窓なしのまま）。
  - **電源投入時のフォルダ**：GPBR5 のフォルダ指定（SWD のホスト、デバッグ用。代わりなし＝以前どおり）＞ `reset_goto`（1〜99 のとき。そのフォルダが読めなければビルドのフォルダに代える＝**ini のせいで起動時に空のドライブにはしない**）＞ ビルドの `NETGD_B4_DIR`（無ければ 01）。`reset_goto` が 0・無い・100〜9999 はビルドのフォルダ。`52 82 0` は今まで通り GPBR5 / ビルドのフォルダ（`reset_goto` ではない）。
  - **Dreamcast のリセット**（応答中に DC_RSTn が立ち下がる、`health` の数え）：`reset_goto` があり（1〜99）、起動のフォルダが GPBR5 でなく、ビルドが `NETGD_B7_RESET_GOTO=1`（既定）のときだけ、`reset_goto` のフォルダへ窓つきで切り替える（ボタンと同じ `win_switch`：再生を止める、読めなければ元のディスクのまま窓なし）。すでにそのフォルダなら何もしない（R160 と同じ）。`reset_goto` があるときは SRST（RESET_SEEN）の直後に `health` を 1 回よけいに呼び、BIOS の最初のコマンドより前に切り替える。切替はコマンドの間だけ（データ相の中ではしない。来ていたコマンドは BSY のまま待つ。`52 82` の読み直しと同じ）。
  - 既定を on にした理由：電源投入時と同じくファイル（`reset_goto` の有無）で決まり、ファイルが無い・`reset_goto` が無いカードは b7v3 のまま。GDmenu の起動では DC_RSTn は 0 回（`b5-10-ram.txt` の語 17）なので GDmenu の道は壊れない見込み。実機で試すにはこの機能入りの ELF が要る。困れば ini から `reset_goto` を消す（書き換えなし）か `NETGD_B7_RESET_GOTO=0` でビルド。
- 実装：
  1. `common/gamecfg/src/ini.rs`：`Diag`（読んだバイト・取れたキー・数でない値・寄せた値・非 ASCII・`=` なし・長すぎる行・切った最後の行）と `Ini::parse_reader_diag(buf, read, tail)`。`Ini` 自体と既存の解析結果は変えていない（`bytes_vs_str.rs` の 20 万件の照合がそのまま通る）。
  2. `common/psload/src/b7ini.rs`（新規、純粋）：`window`・`len_ms`・`boot`・`boot_mount`・`host_dir`・`goto_dir`・`reset_target`・`reset_act`・`ini_in`・`fr_ini`。
  3. `mcu/netgd/src/b4_card.rs`：`mount` を `mount_card`（SD・FAT・NETGD.BIT）と `mount_dir`（GDI / CDI、毎回きれいな状態から）に分けた。`read_ini`（読み込みだけ、上限つき）。
  4. `mcu/netgd/src/b4.rs`：`NETGD_B7_RESET_GOTO`、`SW_OPEN_ENV` / `SW_DETECT_ENV`（b7v3 の `SW_OPEN_MS` / `SW_DETECT_MS` の代わり）、`ini_boot`（ログ・窓・リセットの行き先・起動のフォルダ）、起動の読み込みを `b7ini::boot_mount` で（どちらも読めなければ以前どおりそのフォルダのエスケープ）。
  5. `mcu/netgd/src/b4_srv.rs`：`ini_set`、`btn_switch` の読み直しと窓を `win_switch` に切り出し（ボタンの振る舞い・ログは同じ）、`rst_goto`、`health` で `rst_pend`、`srst` の後の `health`。
  6. flash の記録：`FR_BTN` のビット 24 = GDEMU.ini があった、25 = リセットの切替が有効、26 = 起動のフォルダが `reset_goto`、27 = そのフォルダが読めず代えた、28〜31 = この起動のリセットの切替の回数（15 で止まる）。`psmodel.py` `decode_b4_flash` が「GDEMU.INI (b7v4)」として出す（古い記録は 0 で出ない）。`--b4` は `PF b4 ini` / `PF b4 rst` 行も表示。
- RTT：`PF b4 b7 v4 btn= long_ms= open_env= detect_env= rst_goto=`、`PF b4 ini found=true size= read= cut= rd_err= keys= bad= clamped= unknown= nonascii= noeq= long= cut_tail= ms=`（無ければ `PF b4 ini found=false`）、`PF b4 ini keys open_time= set= detect_time= set= reset_goto= image_tests= high_speed= read_limit=`、問題があれば `PF b4 ini note: ...`、`PF b4 ini eff open_ms= (src) detect_ms= (src) boot= src=ini|build|gpbr5 fallback= rst_goto= build_dir= gpbr5_dir=`、代えたとき `PF b4 ini boot dir= failed (gdi r= esc=) -> fallback dir=`。リセット：`PF b4 rstn n= t= st=`（以前から）の後に `PF b4 rst goto from= to= ok= empty= r= rm_ms= t0= fall_t= open_ms= detect_ms= cdi= nt= secnr=`、または `PF b4 rst goto to= same`、`... ok=false r= back=true`。続く窓は `PF b4 btn win ...` / `PF b4 btn cmd ...`（ボタンと共通）。
- 根拠：`cargo test`：gamecfg 35 + 6 + 9 件（新しい 4 件：`diag_counts_what_was_ignored`・`cut_tail_drops_the_partial_last_line`・`overlong_lines_are_counted`・`arbitrary_bytes_never_panic`）、psload 328 件（新しい `tests/b7ini.rs` 9 件：ファイルなし・キーなしは b7v3、R119 / R129 / R135 の ini の窓、寄せとビルドの優先、起動のフォルダの優先（GPBR5・`reset_goto`・ビルド、0 / 100 / 9999 / 10000 / 数でない）、代わりのフォルダ（読めなければ 01、両方だめならエスケープ、余計な読み込みなし）、リセットの行き先、4 KB を超えるファイル・切れた行・3,000 B の行・乱数のバイト列、flash のビット）、discimg 172 件、`tools/pinfind` unittest 210 件（skip 25）。主ファーム（既定の feature）の `cargo check --release` も通る。
- ELF（コミットしない、`cargo clean -p netgd --release` の後に `NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4`）：`tools/pinfind/out/b7v4-d01q.elf`（`NETGD_B4_AUTOQ_S=600`、sha256 8b6d41fd22318f4f537b7fd184a0f3baa2a4d38cc39d1e75b9772093b2ab9183、flash の終わり 0x94648）、`b7v4-d01.elf`（製品、sha256 793af4325449ba6fb24011db59750d019ee5459902de7bb1b5bc70d1e2aa5dc1、flash の終わり 0x945A0。b7v3 0x93368 から +4.7 KB、記録のページ 0x9FF00 より下）。
- 信頼度：ホストテストとビルドは確認済み。**実機未確認**。ゲーム中のリセット（A+B+X+Y+Start、`arch_reboot`）で DC_RSTn が出るかは未確認（§2.4 (1)）。
- 実機（2026-12-03、b7v4-d01q + v55r、ユーザーの GDEMU.ini = `open_time = 150`・`detect_time = 150`・`reset_goto = 1`）：
  1. ini を読んだ：`keys=3 bad=0 clamped=0`、`eff open_ms=150 detect_ms=150 boot=1 src=ini rst_goto=Some(1)`。GDmenu から Crazy Taxi（16）の起動では DC_RSTn は 0 回。
  2. Crazy Taxi のゲーム中に A+B+X+Y+Start → `PF b4 rstn n=1` → `rst goto from=16 to=1 ok=true rm_ms=5`、窓 150 / 150 ms、最初の TUR に UA 6/28/00、BIOS が REQ_MODE・0x70・0x71・TOC を読み直して **GDmenu に戻った**。ab なし。
  3. `reset_goto = 16`：電源投入で GDmenu を通らず **Crazy Taxi が直接起動**（`boot=16 src=ini`）。タイトル画面で A+B+X+Y+Start → **DC_RSTn は出ず**（`rstn` なし）、純正の本体メニューに戻った（GET_SCD の見張りだけ）。→ ゲームのソフトリセットは DC_RSTn を出す場合と出さない場合がある（場面によるとみられる）。出ないときは切替しない（同じフォルダでも同じ）。
出なければリセットの切替は起きないだけ（ログに `PF b4 rstn` が出ない）。リセット直後の BIOS が窓（SECNR 0x06 → 0x00 → UA）をどう扱うかも実機で見る（純正がリセット時に窓を出すかは記録なし）。
- 関連：R119、R129、R135、R160、R207、`common/psload/src/b7ini.rs`、`common/psload/tests/b7ini.rs`、`common/gamecfg/src/ini.rs`、`mcu/netgd/src/b4.rs`・`b4_card.rs`・`b4_srv.rs`、`tools/pinfind/psmodel.py`。

### R209 b7v5：CD_READ の速さの内訳（CRC が 2/3）、表引きの CRC を引き取りの間に、CYCCNT を読みごとに（Opus）

- 担当：Opus。計画は `ag16k-b7-plan.md` §2.1（実機の内訳・b7v5）。
- 実機の内訳（2026-12-03 の RTT、`PF b4 r` の 23 語）：b7v2 の MvC2（2352 B）で大きな読み 22 本が 587 KiB/s。満杯のチャンク 8,160 B が 13.5 ms：SD 2.86、押し込み 0.69、ホストの引き取り 0.65、**測っていない約 9.3 ms**。これはチャンクの CRC-32（`run6e::crc_word` のビット演算、呼び出し 1 回ずつ、約 210 サイクル/語、逆アセンブルで確認）を押し込みと arm の間に直列で計算していた時間（1 セクタの読みでも 2.2 us/語で同じ）。b7v3 / b7v4（Crazy Taxi、2048 B）は 1 チャンク 13.0 ms（ms の欄から）、1ST_READ 717 セクタ 2.61 s = 550 KiB/s。ロード中のホストの間は壁時間の 8〜18 %。**律速はファームの CRC で、ゲーム側の待ちではない**。
- 見つけたこと：b7v3 / b7v4 の RTT（`r1.log`・`r2.log`・`t2b.log` の後半）は us の欄がすべて 0。probe-rs のセッションが DEMCR を 0 にして CYCCNT が止まっていた（sweep 9 と同じ）。その間は H_START / H_STALL（5 s）、DMAC の 1 片の上限、gather のガード（`b7::gather_slow`）が効いていなかった（ms の `h_max_ms` と `tripped` だけ）。probe なしの製品では起動時の `dwt::on()` が生きているので製品の振る舞いは変わらない。
- b7v5（実装）：
  1. `common/psload/src/b7.rs`：`CRC_TAB`（256 語、const）・`crc_words`（`crc_word` と同じ値）・`CRC_SLICE` = 256・`crc_slice`、`Split`（us、SD、押し込み、引き取りの待ち、CRC、待ちの外の CRC、`other`）・`kibps`・`Tp`（完了した読みの数と、16 セクタ以上の読みの合計・最良・最悪）・`TP_BIG` = 16。
  2. `mcu/netgd/src/b4_srv.rs` `dma_inner`：CRC を押し込みの後でなく、arm の後の引き取りのループで 256 語ずつ（`check()` の後、レベルの読みの前）、残りはループの後（窓を読み直す前）。`R_W0` は最初の語のまま。PIO の data-in / data-out の CRC も表引き（`crc1`）。`NETGD_B7_RD=v4` で b7v4 の道（直列のビット演算、時間は測る）。`R_DRAIN_MAX_US` は v5 では待ちの中の CRC の片も含む（最大で 1 片ぶん）。
  3. `dma_read`・`data_in` の最初に `dwt::on()`。
  4. `mcu/netgd/src/b4_card.rs`：`NETGD_B7_SD_HZ`（`12` 既定 / `24`）。24 MHz は 6.0 の基板で未確認なので既定は 12 MHz のまま。
  5. RTT：起動時 `PF b4 b7 v5 rd= sd_hz=`。16 セクタ以上の完了した DMA 読みごとに `PF b4 rt i= fad= cnt= us= kibps= sd= push= wait= crc= crc_out= other= nch=`（us は take から DMA off まで、wait は各チャンクの arm → 空の合計で中の CRC の片を含む、crc_out は待ちの外の CRC＝律速の分）。`PF b4 sum` の後に `PF b4 tp rd= sd_hz= n= big= bytes= us= kibps= sd= push= wait= crc= crc_out= other= best= worst=`。`psmodel.py --b4` は `tp`・`sdt` 行と `rt` の数・最後の 1 行を表示。
- 期待：1 チャンク 13.5 → 約 4.9 ms（SD 2.86 + 押し込み 0.69 + 引き取り約 1.0（CRC 約 1 ms がこの中）+ 残り約 0.3）。b7v2 / b7v4 の記録に当てると大きな読みは MvC2 587 → 約 1,610 KiB/s、Crazy Taxi 550 → 約 1,370 KiB/s（純正の PIO 2,279 KiB/s に近づく）。CD-DA：DMA のデータ相の間はもともとポンプしない（`au_pump`）、gather の長さは変えていない。
- 根拠：`cargo test`（psload）330 件（`tests/b7.rs` に 2 件：`table_crc_is_the_bitwise_crc`（zlib の検査値 0xCBF43926、0〜12,247 語の乱数で全体と片ずつ（途中で引き取りが終わった形も）がビット演算と一致、表の値）、`throughput_split_and_sums`（KiB/s、`other` の飽和、小さな読みは数えるだけ、最良・最悪・合計））、discimg 172 件、`tools/pinfind` unittest 210 件（skip 25）。`NETGD_B7_RD=v4 NETGD_B7_SD_HZ=24` のビルドと主ファーム（既定の feature）の `cargo check --release` も通る。
- ELF（コミットしない、`cargo clean -p netgd --release` の後に `NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4`）：`tools/pinfind/out/b7v5-d01q.elf`（`NETGD_B4_AUTOQ_S=600`、sha256 2c79ef54dfcebaf98f59f782f33001bd501cbf8f24758f877d7496dc6dd7f93f、flash の終わり 0x94FB8、2 回のビルドで同じ）、`b7v5-d01.elf`（製品、sha256 4afb4e48ee5b94861e9b558e3462b3448cf2a5b159543bad0bb6b9274e233dae、flash の終わり 0x94F08。b7v4 から +2.4 KB、記録のページ 0x9FF00 より下）。SRAM0 の静的領域 7,156 B（+48 B、スタック約 9.2 KB）、SRAM1 15,108 B（変わらず、`.b4keep` まで 1,020 B）。
- 実機で見るもの：§2.1 の b7v5（下の手順）。`PF b4 rt` の `kibps` と `crc_out`、`PF b4 tp`、CRC が今まで通り GDI と一致すること（`psmodel --b4` の照合）。
- 信頼度：ホストテストとビルドは確認済み。**実機未確認**。CRC の約 9 ms は記録の残りと逆アセンブルの見積もりの一致による（v4 のビルドなら `crc_out` で直接見える）。
- 実機（2026-12-03、b7v5-d01q + v55r、GDmenu → Crazy Taxi、RTT 5 分）：
  1. Crazy Taxi の 1ST_READ（FAD 548433 × 717）：**855 ms・1,678 KiB/s**（b7v4 は 2,606 ms・550 KiB/s、約 3 倍）。内訳 sd 477 ms・push 125 ms・wait 140 ms・crc 244 ms（うち crc_out 110 ms）。
  2. 32 セクタの読み（FAD 497777〜）：1 回 38〜39 ms・1,630〜1,710 KiB/s（b7v4 は 115〜118 ms）。
  3. 全体：`PF b4 tp n=434 big=370 bytes=25.6 MB kibps=1451`（sd 8.4 s・push 2.2 s・wait 4.7 s・crc 4.2 s・crc_out 1.9 s）、`sdt trips=0`、`sdm fallback=0`、ab なし。ユーザー：「少し早くなった気がする」、遊べた。
  4. GDmenu の 1ST_READ（CDI 2336 B、FAD 181 × 292）は 2,559 ms のうち wait が 2,291 ms：本体側の引き取り（MIL-CD の小さい DMA のくり返し）が律速で、ファームの側ではない。
  5. 残り：SD が約 1/3、CRC の残り（crc_out）が約 1/10。次は SD 24 MHz（未検証、`NETGD_B7_SD_HZ=24`）か CRC の残りを減らす。

### R210 b7v6：SD を 24 MHz に（実機確認して標準に）

- 担当：Opus（メイン）。b7v5 のビルドスイッチ `NETGD_B7_SD_HZ=24` を実機で試し、問題がなかったので既定を 24 MHz にした（`b4_card.rs` `SD_HZ`、`12` で b7v5 の 12 MHz に戻せる）。SDCLK = MCK 96 MHz / 4 = 24.000 MHz、標準速度モード（CMD6 なし、上限 25 MHz）。Sonnet の書き込み前レビュー：OK（起動時の SD・FAT・NETGD.BIT の失敗は逃げ道、応答中の誤りは回数の限られた読み直しで、壊れたデータは渡さない。SD には書き込まない）。
- 実機（2026-12-03、b7v5s24-d01q + v55r、GDmenu → Crazy Taxi、RTT 5 分）：`PF b4 tp sd_hz=24000000 n=349 big=263 bytes=18.7 MB kibps=1630`（12 MHz の b7v5 は 1,451）、`sdm nrd=4692 nsec=9831 fallback=0`、`sdt trips=0`、エラーなし。Crazy Taxi の 1ST_READ（FAD 548433 × 717）**696 ms・2,061 KiB/s**（12 MHz は 855 ms・1,678、b7v4 は 2,606 ms）。32 セクタの読み 31 ms・2,060 KiB/s。ユーザー：問題なし。
- ELF（コミットしない）：`tools/pinfind/out/b7v6-d01q.elf`（試験、自動静止 600 s）sha256 9b78937a60003be44071a7e5937f025e341a8c0a7dd8ddacd0ba17be726fba23（実機で試した b7v5s24-d01q とは、ソースの行番号の 3 バイトだけ違う）、`b7v6-d01.elf`（製品）65c652bad691093542dbed5f3fc584abe4d0ee1cdf728c83386235222caabbb5。
- 残り：CRC の残り（crc_out、全体の約 1/8）と SD（約 1/3）。大きな 1 回の読みは純正（約 2,279 KiB/s）の約 9 割、全体の平均は約 7 割。
- 関連：R209、`mcu/netgd/src/b4_card.rs`、`mcu/embassy-atsam3/src/hsmci.rs` `set_clock_hz`。

### R211 B7 項目 7：常駐部の決定と P1〜P3（16 KB の常駐部、b4 を 0x84000 に、NETGD.OGF の自動更新）（Opus）

- 問い：`docs/research/ag16k-b7-resident-plan.md`（c27400dc）の推奨をオーナーがすべて採用（2026-12-04）。その P1（配置の定数）・P2（常駐部の開発用ビルド）・P3（b4 をアプリに）を実装する。実機・書き込み・probe-rs は無し。
- 決定（オーナー、2026-12-04）：常駐部 16 KB（0x80000〜0x83FFF、情報ブロック "NGRS" は 0x83FF0）、アプリ 0x84000〜0x9FDFF、0x9FE00 は予備、0x9FF00 は b4 の記録で触らない。ファイルは SD のルートの `NETGD.OGF`。更新は **b4 がカードに違う `NETGD.OGF` を見つけたら自動**（GPBR0 の要求＋リセット）、電源投入時のボタンは予備（違う `NETGD.OGF` があれば更新、無ければ今の b4 の逃げ道）。常駐部は FPGA を起こさない。2 本目のアプリは置かない（戻すのは古い `NETGD.OGF`＋ボタン）。常駐部は**ロックしない**（T1〜T7 の後、別の OK で）。ネットワークは後で SD にファイルを置くところまで。移行は SWD で、書くたびに確認。LED は `fw-bootloader.md` §2-3 の表に、常駐部は長い点灯を前置き。
- P1（`mcu/bootcore`、`tools/fwimage`）：feature `layout-16k`（`board-v60` が有効にする）で `LAYOUT` 0x4000、`APP_BASE` 0x84000、`APP_END` 0x9FE00（`APP_MAX_LEN` 0x1BE00）。ロック領域の大きさ `LOCK_REGION`（8 KB）を `LAYOUT` から分けた（`lock_mask_at` が `LAYOUT` で割っていた）。`fcr` の許可リスト：EWP はアプリのページだけ（16 KB では 64〜509。ページ 510・511 は不可）、SLB は常駐部の各領域の先頭（0 と 32）、`lock_resident` は外れている領域だけ SLB。新関数 `ogfw::app_differs`（b4 の比較）。テスト：既定 144 件・`--features layout-16k` 143 件すべて通過（電源断の総当たりは新配置でも、記録ページと予備ページが変わらないことを追加で確認）。共通ベクタ（8 KB 用）の 5 件は 16 KB では外し、`tests/layout16k.rs` 4 件で置き換え。`fwimage --layout 8k|16k`、`seal-resident --elf-out`（CRC を埋めた ELF）、Python のテスト 60 件（5 件追加、3 skip）。例 `check_ogf`。fwupdater 15/15（形式 2・v5.5 用で 8 KB のまま）。
- P2（`mcu/resident`、新規、単独のワークスペース）：起動（`.ramfunc` のコピー）、クロック 96 MHz（embassy-atsam3 と同じ手順と値）、PA20（最初が High なら即、Low なら 1 s 後に 10 ms 間隔 5 回、b4 と同じ規則）、HSMCI のポーリング（1 ビット、400 kHz で識別、12 MHz で CMD17、CRC 誤りで 6 MHz、b4 の再試行の段 20〜3000 ms）、`bootcore` の判断・FAT32・OGFW の検査・更新、EEFC は RAM 上の 1 関数（`eefc_ram`、FWS 6 は bootcore、EWP のタイムアウトは RAM から `RSTC_CR`）、LED（PB18、長い点灯 1 s ＋回数）、`handoff()`（WDT_CR → LED・SD を入力に → FWS 4 → GPBR0/1 → 100 µs → SysTick を戻す → VTOR・MSP・分岐）。feature `dev`（既定）：SLB なし、未封印を受け付ける。大きさ：コード 9,262 B / 16,384 B（`recover` 2,564、`memcpy` 682）、`.ramfunc` 100 B。`check_resident.py`：16 KB 全体を読み込む、情報ブロック、`.ramfunc` から外への分岐なし、`WDT_MR`・GPBR2〜7・SGPB/CGPB・ROM IAP の定数なし（LLVM の道具がこの PC に無いので Python で）。
- P3（`mcu/netgd`）：`b4,resident` を許可（`compile_error!` から外した）。`link/sam3u2e_resident16.x`（0x84000、長さ 0x1BE00、`.b4keep`、`__eimage`、上限の ASSERT）、`build.rs` が `board-v60,resident` で選ぶ。`b4_card::ogf_check`：マウントの直後・`NETGD.BIT` の前に `NETGD.OGF` のヘッダと最後の語を読み、`app_differs` が真で規則 X6 が許せば `request_recovery()`。`b4.rs`：常駐部の報告に `BTN` があれば、書いていない起動は逃げ道 (b)、書いた起動は逃げない。`b4_flash::image_end` は `__eimage`。`NETGD_BUILD_TAG`（ログだけに出る文字列、T4 の 2 版用）。素の b4（0x80000）は今のままビルドできる。CI：`b4`・`b4,resident`・常駐部のビルドと検査、bootcore の `layout-16k` のテスト。
- 成果物（コミットしない、`tools/pinfind/out/`、`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096`）：`resident-dev.elf`（sha256 af289fc2…、0x80000〜0x84000 の 16,384 B、CRC 0x03811a81）と同じ中身の `resident-dev.bin`（b89dfc68…）、`b7v7-app.elf`（封印済み、fbde0aee…、0x84000〜0x99A00、88,576 B）、`NETGD.OGF`（42dac715…、89,088 B、トレーラ 0x81ae0880）、`b7v7b-app.elf`（05ef5385…、`NETGD_BUILD_TAG=b7v7b`）と `NETGD-b7v7b.OGF`（bdf480da…、トレーラ 0x38f54de9）、`NETGD-bad.OGF`（b7v7b の 1 バイトを反転、2f9881df…、CRC 不一致の試験用）、`b7v7-mono-d01.elf`（今のソースの素の b4、0x80000〜0x94F18、415daf98…）。戻し先は既存の `b7v6-d01.elf`（65c652ba…、R210 の製品）。
- 未確認（実機）：常駐部のすべて（クロック、HSMCI のポーリングの初期化、EWP の RAM 関数、引き渡し、PA20、LED）。手順と T0〜T7 は計画書 §7。Sonnet のレビューと Fable のデバッグの後、書くたびにユーザーの OK。
- **追記（Fable のデバッグ F1〜F6 を直した、0735522b の次）**：F1 引き渡しの待ちを 2 ms に（20 kHz の RC でも WDDIS を失わない）、b4 は `WDT_MR` を読み返して RTT に出し、効いていなければ tick で巻き戻す、`wdt.rs` の説明を直した。F2 ボタンで更新した起動は待機を High に（`psload::b4::after_resident`）。F3 要求による失敗の LED は 1 回、b4 は中身で拒否されたファイル（結果 5・8）を 0x9FE00 に覚えて二度と頼まない（`ogf_action`、`OGF_MEMO_*`）。F4 常駐部の FAT は MBR の種類を見ない。F5 `fwimage seal` が隙間を 0xFF の PT_LOAD で埋める。F6 SD の待ちを短く、試行ごとに WDT を巻き戻す。テスト：bootcore 145／144、psload 332、fwimage 62（3 skip）、fwupdater 15。成果物は `resident-dev2.*`、`b7v8-app.elf`、`NETGD.OGF`（58873ccd…）、`NETGD-b7v8b.OGF`、`NETGD-bad.OGF`、`b7v8-mono-d01.elf`（計画書 §8、古いものは `out/old-0735522b/`）。移行の手順に GPBR0〜7 の保存、M2 の後の記録ページの照合、`--chip-erase`・`--restore-unwritten` の禁止、M0〜M2 の間はカードを抜く、を足した（§8-3）。
- **追記（Sonnet の書き込み前レビュー S1・S2・N1・N2、e36324d2 の次）**：S1 常駐部は MCK が PLLA のまま（PMC を残すリセットの後）なら主クロックへ移してから PLLA を書く（H11 の説明）。S2 覚え書きの鍵に中身の CRC-32 を足し、壊れたコピーを覚えた後に正しいファイルを入れ直せば頼む（`ogf_memo_may_hold`・`ogf_memo_holds`、テスト追加）。N2 `b4_flash::ewp` は実行時に 510・511 以外を拒否。N1 古い説明。テスト：bootcore 145／144、psload 333、fwimage 62（3 skip）、fwupdater 15。成果物は `resident-dev3.*`、`b7v9-app.elf`、`NETGD.OGF`（1e91c9b6…）、`NETGD-b7v9b.OGF`、`NETGD-bad.OGF`、`b7v9-mono-d01.elf`（計画書 §9、古いものは `out/old-e36324d2/`）。手順：M0 で 0x9FE00 が全部 0xFFFFFFFF か確かめる、M2b は `psmodel.py --b4-prev` で有効・seq が M0 以上、予備の SD（`NETGD.OGF` = b7v9）を用意し M0〜M2 は挿さない（§9-3）。
- 関連：`docs/research/ag16k-b7-resident-plan.md` §7、`docs/design/resident-app-contract.md` §11、`tools/fwimage/FORMAT.md`、`mcu/{bootcore,resident}`、`mcu/netgd/src/{b4,b4_card,b4_flash,resident,main}.rs`、`mcu/netgd/link/sam3u2e_resident16.x`。
- **実機（2026-12-04、移行と T1〜T7）**：M0（読むだけ：記録 seq 49、0x9FE00 は空）→ M1 `resident-dev3.elf`・M2 `b7v9-app.elf`（どちらも verify OK、記録はそのまま）→ M3 GPBR を 0 に。結果（GPBR1）：T1 ボタンなし 0x4EB10000・GDmenu・Crazy Taxi を 1 分以上でリセットなし（F1）。T2 ボタンを押したまま 0x4EB10103・b4 は逃げ道 (b)（繰り返しは各 1 回だけ）。T4 `NETGD-b7v9b.OGF` で 0x4EB10601、0x84000〜0x9A1FF が b7v9b と一致、次の電源投入は 0x4EB10000。b7v9 へ戻す更新も 0x4EB10601。T4b は b7v9b が入った状態では版の印が同じで頼まない（正しい）。b7v9 の状態で `NETGD-bad.OGF`：0x4EB10208、0x9FE00 に `B4OR`・90,624・0x41ac1c6c・0x48553f12・0xdca467ac、次の電源投入は 0x4EB10000（ボタンに触れた回は 0x4EB10108：常駐部が自分で断り、b4 は逃げ道）。T4c 正しい b7v9b を置き直すと 0x4EB10601（S2）。T5 は LED が見えないので SWD で 0x90000 の 1 ページを 0xFF にし、電源投入で 0x4EB10401（頼みなしで書き直し、ページは元どおり）。**T6 で不具合**：ボタンを押し続けたまま b4 の応答が始まると、F2 で idle を High にした `b7sw::Press` がそれを 3 秒の長押しと数えて静止（記録 seq 50、ab=17、up 2071 ms）。直した（b73153d7：BTN＋WROTE の起動では `Btn::new_held`・`Press::new_held` で離されるまで数えない、psload 335 件、Sonnet の書き込み前レビュー OK。残る細目：`wait_up` は 1 回の High で解ける）。`NETGD-b7v10.OGF`（3390d0ae…、91,648 B）をボタンを押したまま 5 秒で書かせて 0x4EB10501、GDmenu とゲームが止まらない（記録は seq 50 のまま）。T7：0x80000〜0x83FFF は `resident-dev3.bin` と一致、記録は有効。ロック（T8）はまだ。今の実機は常駐部 resident-dev3 ＋ b7v10。

### R212 B8：BBA 経由のファーム更新（設計 A、P0〜P3）（Opus）

- 担当：Opus（サブエージェント、実装）。問い：ユーザーの決定（2026-12-04、設計 A：SD に前もって置いた `NETGD.OGF` を b4 がその場で上書き、dcload-ip で走る Dreamcast のプログラムが `/pc/NETGD.OGF` を運ぶ、画面の確認で APPLY、ヘッダを最後に書く順、`0xE0` のベンダー命令、版の確認で NetGD 以外には送らない）を P0〜P3 として実装する。実機・probe-rs・SD（E:）・push はしていない。設計と試験計画は `docs/research/ag16k-b8-bba-update-plan.md`。
- 結論：
  - **後ろに詰め物をしたファイルは今の常駐部が断る**（`bootcore::update::validate` はファイルの終わりまでヘッダを読み、0xFF / 0x00 の 512 B を `BadHeader`、何も消さない）。b4 の起動時の検査は長いファイルを受け付ける。常駐部を変えない代わりに**イメージの中を詰める**：`fwimage.py fill` / `build --fill` がアプリの後ろ（末尾 CRC の前）を 0xFF で埋めて記述子・CRC・ヘッダを付け直す。6.0 では常に 114,688 B。試験 `layout16k.rs` `a_filled_image_is_installed`・`padding_after_the_image_is_refused`（確認済み、ホスト）。
  - プライマリの書き込み FIFO は 32 語、SET_MODE の data-out は 6 語までの前提（`run6::pop_ok`）。WRITE の 512 B は**スロット 19 bit 2 の PIO 書き込みフロー制御で 1 つの DRQ ブロック**として、ホストが書く間に取り出す。ホストは 1 語ごとに DRQ を見る（一次資料：`ide_device.py`。プライマリでの使用は実機未確認）。
  - `psload::b8ogf`：`0xE0` 副命令 VERSION 3 / INFO 0x0A / OPEN 0x0B / WRITE 0x0C / VERIFY 0x0D / APPLY 0x0E（後の 4 つは鍵 "NGOF"）、地図の検査（データ領域の中、FAT・予約領域・区画の前・ルートの最初のクラスタに無い、重ならない、大きさ 1,024〜512+0x1BE00）、セクタ → LBA、ヘッダを最後に書く状態遷移、APPLY の判定（このボードのヘッダ、イメージがファイルいっぱい、CRC、今のアプリと違う、覚え書きに無い、X6）。カード差し替えは OPEN で区画の先頭・ボリューム番号・FAT の配置・ファイルの先頭クラスタと大きさを起動時と比べる。
  - b4（`b4_ogf.rs`）：`0xE0` をどの表より先に答える。WRITE は `Sess::write` が出した LBA だけ CMD24（b4 の SD クロック、既定 24 MHz）→ CMD17 で比較。APPLY は GOOD の 200 ms 後に R14 → バス・FPGA → SD の線、GPBR4 = `B4SP`、`request_recovery()`。`NETGD_B4_OGFW=0` か `resident` なしでは `0xE0` は今までどおり未知。`b4_srv.rs` は `xchg` の完了を `complete()` に出し、`data_in` を out-of-line にしただけ。
  - `tools/netgd-ogfput`（KOS、DreamSDK でビルド確認）：`52 00` → `E0 03`（OGDM＋機能 0x10）→ INFO → ファイルの検査（netgd-fwupd の `fwcore.c` を `FW_LAYOUT_16K` で）→ OPEN → ヘッダ無効 → 1..n-1 → VERIFY → ヘッダ → INFO（Committed）→ A / START 0.5 秒長押し（B は今はしない：次の電源投入で入る）→ APPLY → 新しい b4 の INFO を最大 60 秒待つ。
  - `psload::b4::Btn`：押したままのボタンは `BTN_SAMPLES` 回続けて離れて見えるまで待つ（R211 T6 の Sonnet の細目）。
- 根拠：コミット 74dc5471、f278afc2、f695fb60、01c2950a、94ba03ed（と文書のコミット）。試験：psload 350（+15）、bootcore 145 / `layout-16k` 146、fwimage 66（3 skip）、netgd-ogfput 4,962 項目（電源断を書き込みごとに 3 種）、netgd-fwupd 1,001 項目（既定の 8 KB は不変）。大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096）：イメージ 91,136 → **97,280 B**（使用 90,692 → 97,156）、`NETGD_B4_OGFW=0` は 90,624 B。`--features b4` もビルドできる。
- 信頼度：ホスト試験とビルドは確認済み。実機は未確認（プライマリの書き込みフロー制御、b4 からの CMD24、サービス中の要求、`ata_kos.c`、確認画面）。目標の +2 KB に対し +6.5 KB。
- Opus による検証：実装者自身（別のレビューはまだ。書き込み前に Sonnet のレビューが要る）。
- 実機試験の計画：計画書 §7（P4-0 新しい b4 を詰めた `NETGD.OGF` で入れる、P4-1 INFO だけ、P4-2 捨ててよいカードで書いて適用せず PC で一致と FAT 不変、P4-3 適用、P4-4 書き込み中の電源断、P4-5 再起動中の電源断）。
- 関連：`common/psload/src/b8ogf.rs`、`mcu/netgd/src/{b4_ogf,b4_card,b4_srv,b4}.rs`、`tools/fwimage/fwimage.py`、`tools/netgd-ogfput/`、`tools/netgd-fwupd/fwcore.{c,h}`、`mcu/bootcore/tests/layout16k.rs`。

- **Sonnet の書き込み前レビュー**：OK（必須の修正なし。細目：書き込みのフロー制御は実機未確認、サービスのスタックに約 1.5 KB、`St::Idle` の説明）。
- **実機（2026-12-04、P4）**：成果物（コミットしない）`NETGD-b7v11.OGF`（ee4b3954…）と `NETGD-b7v11b.OGF`（c845f4c0…、タグだけ違う）、どちらも 114,688 B。**P4-0** b7v10 から SD の自動更新で b7v11 を入れた：0x4EB10601、0x84000〜 の 114,176 B が中身と一致、次は 0x4EB10000、ゲームも問題なし。**P4-1** 最初は `52 00` に答えなかった：dcload-ip（MIL-CD 起動）の下では G1 ATA のバス保護が 0 のままで、パケットが b4 に届いていなかった（RTT の ntot が増えない）。ツールで KOS `cdrom_init` の前半（BIOS を読む）だけを行うよう直し（285a90d5、ドライブにはコマンドを送らない）、0 → 3 になって `52 00`・`E0 03`（OGDM 3、機能 0x10）・`E0 0A`（114,688 B、1 か所）が答えた。**P4-2**（普段のカード、前後を PC で控えた）BBA で b7v11b を 224 セクタ書いて照合、B で適用せず：カードの `NETGD.OGF` は b7v11b とバイト一致、他の 61 ファイルの一覧（大きさ・日時）とハッシュは同じ、`NETGD.OGF` の日時も同じ（ディレクトリ不変）、chkdsk 問題なし。次の電源投入で b7v11b が入った（0x4EB10601、一致）。**P4-3** 同じ起動の中で 2 回目の要求は規則どおり断る（「power-cycle to install」）。要求のない起動で書いて A：本体がリセットし常駐部が入れ、約 3 秒でツールが「Installed」（0x4EB10601、0x84000〜 が b7v11b と一致、末尾 0x1ec0f55e）。**P4-4** 人の手では書き込み（数秒）の途中を狙えないので、`make TEST_PAUSE_AT=112` の試験用ビルドで 112/223 で止めて電源断：次の起動は 0x4EB10000 で b7v11 のまま（ヘッダ無効のファイルは頼まない、覚え書きも増えない）、普通のツールで書き直すと最後まで通った。**P4-5** A の直後の電源断は間に合わず（常駐部が約 3 秒で書き終えた）、常駐部の書き込み中の電源断は R211 T5 と同じ道なのでそちらで代える。今の実機は常駐部 resident-dev3 ＋ b7v11b。
- 気づき：VERIFY と OGF 検査の「CRC 0x2144df1c」は CRC-32 の残差（中身＋自分の CRC の CRC は常に同じ値）なので、版の見分けには使えない。版の一致は末尾語と長さで見ている。

### R213 B7 項目 5：断片化・3〜4 桁のフォルダ・長いトラック名（Opus）

- 担当：Opus（サブエージェント、実装）。問い：B7 §2.5 の (1) 32 連続領域を超えるトラックが読めない、(2) フォルダが 01〜99 だけ、(3) GDI のトラック名が 32 B まで、を RAM を抑えて直す。実機・probe-rs・SD（E:）・push はしていない。
- 結論：
  - **断片化**：`fatmap::extent::ChainMap<W, C>`（新規、純粋）。起動後最初の読みでチェーンを 1 回たどり、最初の W 領域（窓）と C 個の目印（`stride` = ファイルのクラスタ数 ÷ C の切り上げごとのクラスタ番号、目印の位置は添字から決まるので 4 B ずつ）を持つ。W 以下のファイルは窓が全体（以後 FAT を読まない、B4 の地図と同じ）。それより多いファイルは窓の外の読みで、手前の目印から最大 `stride` クラスタたどって読みの位置へ、そこから W 領域（最大 `REFILL_SPAN` = 2,048 クラスタ先まで、W 個目で止める）を窓に。後ろへのシークも同じ上限（主ファームの `lazy-extents` の `Window` は後ろへは先頭からたどり直す）。b4 は `TEXT` / `AEXT`（`Vec<Extent, 32>`）を `ChainMap<32, 64>` の `TMAP`（SRAM1、NOLOAD、`EXT_CL` が有効を示す）・`AMAP`（.bss）に。FAT の 512 B は `map_build` / `map_miss` のスタック（窓に当たる道は `hit()` だけで FAT のバッファを作らない）。`NETGD.BIT`・GDI 本文・`NETGD.OGF` の 16 領域は変えない（OGF は設計どおり、BIT は下の未決）。
  - **フォルダ 01〜9999**：番号は 8.3 名が 2〜4 桁の数字・拡張子なしのディレクトリ（`discimg::slot::number_of`、先頭ゼロ可、同じ番号はディレクトリ順で先）。`run6h::gd_target` を「番号を 1 つずつ `has(n)`（1 回ごとにルートを読む）」から「`scan` でルートを 1 回読み近い 16 個（`GdNear`）を集め、存在するフォルダだけ `has(n, cl)`」に。16 個未満のまとまりは最後とみなし、もう 1 回は読まない。01〜99 のカードでは答えは同じ（旧テストをルートの順を混ぜて通す）。型は u16（`b4::Cfg::dir`、`folder_ok`、`b7ini` の `goto_dir` / `boot` / `reset_target` / `RstAct`、`NETGD_B4_DIR` は 1〜4 桁）。GPBR5 の 7 ビット欄は 1〜127 を受け付ける（以前は 100〜127 で語ごと無視）。記録の語：`P_DISC` は 256 以上の番号の bit 8〜13 を bit 9〜14 に（`b4::p_disc`、255 以下は b7v6 と同じ語、psmodel も対応）、`P_GD`・`TR_C52` は 255、`FR_BTN` は 127 で飽和（`dir8`、`fr_btn_sw`）。
  - **長い名前**：既に R86（コミット 35285878）で `discimg::MAX_NAME` = 128、`fat.rs` `lookup` の `LfnMatcher<128>`。§2.5 の「32 B」は古い記述。R213 は FAT32 イメージでの通し試験だけ足した。
  - **実機用の道具**：`tools/mksdcard/fragcopy.py`（チャンクごとに詰め物のファイルを挟んで書き、FAT32 ドライバの順の割り当てで断片化させる。`--long-names` でトラック名を 32 B 超にし `.gdi` も書き換え）。
- 根拠：コミット 2744fd13・5386c55d（ChainMap）、4108f178・8f53d0ab（b4 の地図と要約の行）、52103a8f（psload の通し試験）、ece02739・6e66d257（フォルダ）、c3480e81（長い名前の試験）、50ca7b03（fragcopy）。試験：psload 354（+4：`b7_frag` 1、`run6h` 3）、fatmap 107（`extent` +6、`b7_long_frag` 1）、tools/pinfind 210（25 skip）、fragcopy 4。`psload/tests/b7_frag.rs`：合成 FAT32（4 KB クラスタ）、2 / 32 / 33 / 100 / 1,000 領域（カード順と混ぜた順）の 2048 / 2352 B トラックを `gather_sectors` で 1,500 回（3 回に 1 回はランダムなシーク）、全バイト一致・読みが領域をまたがない・窓に収まるファイルは FAT 0 回。詰め直し 1 回の FAT セクタ読み：カード順 1,000 領域で平均約 2.4、33 領域のファイルは 1,500 読みで 42 回だけ詰め直し、混ぜた順（最悪）1,000 領域で平均約 38。大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096）：イメージ 97,280 → **98,816 B**（使用 97,156 → 98,628、上限 114,176）。RAM：SRAM1 +552（残り 472 B）、SRAM0 の静的領域 +52 B（.data 840 → 844、.bss 3,108 → 3,156、スタックの残りがその分減る）。`--features b4`・既定の主ファームもビルドできる。`NETGD_B4_DIR=0150` もビルドできる。
- 信頼度：ホスト試験とビルドは確認済み。実機は未確認（PC の FAT32 ドライバが本当に交互に割り当てるか、詰め直しの時間、3〜4 桁のフォルダでの GDmenu の一覧）。
- Opus による検証：実装者自身（別のレビューはまだ。書き込み前に Sonnet のレビューが要る）。
- 実機試験の計画：`ag16k-b7-plan.md` §2.5「R213 の実機試験」。gd_b0hello を `fragcopy.py` で `E:\150`（断片化 + 3 桁）、`E:\0152 --long-names`（長い名前）、市販ゲーム（例：Crazy Taxi）を `E:\0151 --chunk 262144`（約 4,000 領域）。見る行：`PF b4 map ... runs= (fragmented: windowed)`、要約の `PF b4 map builds= frag= miss=`、`PF b4 sdm ... fallback=0`、`PF b4 trk ... file=`（長い名前）、ロード時間を連続のフォルダと比べる、ボタンが 99 → 150 → 151 … → 01 と進む、`reset_goto=150`。
- 未決：`NETGD.BIT` も 16 領域まで（4 KB クラスタのカードで断片化すると起動しない：今までどおり ESC_BIT）。同じ `ChainMap` にするか（約 +550 B）。データの地図は 1 つなので、2 つのデータトラック（トラック 3 と最後）を行き来するゲームでは切り替えのたびにチェーンを全部たどり直す（R213 前から同じ。1 GB・32 KB クラスタで FAT 256 セクタ）。
- 関連：`common/fatmap/src/extent.rs`、`common/fatmap/tests/{extent,b7_long_frag}.rs`、`common/psload/src/{run6h,b4,b7ini,b7sw}.rs`、`common/psload/tests/{b7_frag,run6h,b4,b7ini}.rs`、`mcu/netgd/src/{b4_card,b4_srv,b4}.rs`、`tools/pinfind/psmodel.py`、`tools/mksdcard/fragcopy.py`、`docs/research/ag16k-b7-plan.md` §2.5。

- **Sonnet の書き込み前レビュー**：OK、ただし 2 点を直してから。(1) `read_sectors` の時間に窓の詰め直し（FAT の読み）が入り、b7v1 の `gather_slow` が 1 回の詰め直しで CMD18 を電源断まで止めうる → 詰め直しの us（`MAP_MISS_US`）を差し引いて判定（`b7::gather_card_us`、ホスト試験 `b7.rs`）。`PF b4 sdt` の数字もカードの分だけ。(2) `map_build` / `map_miss` の FAT たどりで心拍が打たれず、長いチェーンで `HB_MS`（10 s）を超えうる → FAT の 1 参照ごとに `beat()`。細目：詰め直しの失敗を数えて最初の 1 回をログ（`PF b4 map miss failed`）、要約は `PF b4 map builds= frag= miss= miss_fail= miss_us=`。イメージ 98,816 → **99,328 B**（使用 99,140）、.bss +8 B。

- **実機（2026-12-04）**：b7v12（`NETGD-b7v12.OGF` fef1827b…、99,328 B の本体）を SD の自動更新で入れた（0x4EB10601、0x84000〜 が一致）。カードに `fragcopy.py` で 150（gd_b0hello、32 KB ごと）、0151（Crazy Taxi、256 KB ごと）、0152（gd_b0hello、長い名前）を足した。GDmenu の一覧は 17〜19 行目に 150・0151・0152 を出した（3〜4 桁の番号が一覧と選択で通る）。0151：トラック 03（約 1.1 GB）は 4,524 回に分けて書いたが FAT 上は 144 か所（`map cl=3867193 runs=144 stride=566 (fragmented: windowed)`）。起動して遊べた。要約は `map builds=22 frag=2 miss=20 miss_fail=0 miss_us=193504`（たどり直し 1 回あたり約 10 ms）、`sdm fallback=0`、`sdt trips=0`、平均 1,692 KiB/s（普段のフォルダと同じ）。0152：`trk … file=NetGD fragmented long track name test (Track 01).iso` などで 5 トラックを見つけ、カラーバー。150：カラーバー。ボタンでの 99 → 150 の順は未確認。

### R214 B7 項目 8：堅牢性（b7v13）。止まり方の区分、SD の読み直しと再初期化、止まりからの復帰リセット（電源投入ごとに 3 回）、スタックの最高水位（Opus）

- 担当：Opus（調査・ファーム・ホストテスト・ビルド・文書）。ブランチ build/netgd-b4（35fa298b の上、push しない）。実機・probe-rs・SD カードには触れていない。
- 問い：どの ab で止まったら止めたままにすべきか、どれは復帰してよいか。SD の読み誤りで応答中に立ち直れるか。止まったら電源を切るまで固まる（ゲームが固まって見える）のを、安全を崩さずに減らせるか。スタックの余裕。
- 区分（`ag16k-b7-plan.md` §2.8 の表）：**止めたまま**＝ab 1〜4（g1gate_p の健康）、6（ガード）、11（DMACK / DMARQ）、13（理由が見張りでない trip、panic・HardFault）。**復帰**＝5・7・8・9・10・12・14・15・16（読み返し・語数・SRST・見張り）。**依頼**＝17・18。実機で起きた止まりは ab 5 の 1 回（b6v6 で原因を直した）と 17 / 18 だけ。応答中の SD の読み誤りの記録はない（R210 の 9,831 セクタで fallback=0）。
- 実装（b7v13）：
  - `psload::b7rob`：`ab_class`・`ab_eff`、`rec_next`（GPBR0 に常駐部の要求があればしない）、`SdRec` と `read_with_rec`（読み直し 2 回 → 再初期化 1 回 → もう 1 回、再初期化で救えない読みが 3 回続いたら再初期化を休む）、注入（`inj_due`・`inj_fails`・`inj_stop_due`）。`psload::b4`：`rec_mark` / `rec_of`（GPBR4、上位 0xC4・n と補数・フォルダ、RSTC_SR がソフトウェアのリセットのときだけ）、`REC_MAX` = 3、`END_REC` = 6、`FW_REC` = 9、ブートレコードの空きビット（`P_PHASE` 31:16 = スタックの最高水位、`P_SD` 31:16 = 再初期化 / 読み直し）。語の配置・版は変えていない。
  - ファーム：`card::win_load_rec`（DMA・PIO の CD_READ の両方。最初の読み込みは今までの道のまま）、`sdcard::reinit_sync`（`init_recover` の 1 回分の前置き + `init` を `block_on` で、待ちは busy）、`b4.rs` `rec_try`（区分 b → `fpga_off` のあと記録、SD の線を放し、GPBR4 = `rec_mark`、RSTC PROCRST | PERRST。tick の遅い trip の道も）、復帰の起動は同じフォルダ（だめなら電源投入のフォルダ）、b4 でもスタックを塗る（`stack.rs`）、`walk_dir`・GDI の本文・トラックの検索のブロックをスクラッチに（`card::gdi` 2,032 → 1,176 B）。
  - 行：`PF b4 b7 v13 rec_n= rec_max= sderr_n= stop_at= stop_all=`（起動時）、`PF b4 rec boot n= max= dir=`（復帰の起動）、`PF b4 rec sd fail|reinit|end ...`（最初の 24 件）、`PF b4 rec stk_used= stk_res= stk_free= sd_retry= sd_reinit= sd_reinit_ok= sd_saved= sd_lost= rst_n= rst_max= sderr_n=`（要約ごと、10 s）、`PF b4 rec reset ab= trip= n= max= dir=`（復帰のリセットの直前）、`PF b4 rec inject stop`（試験ビルド）。
  - psmodel：`--b4-prev` とフラッシュのページで復帰の語（「recovery reset n of 3, folder NN」、ソフトウェアのリセットでなければ「NOT taken」）、end 6、理由 9、スタックの水位、SD の復帰の数。古い記録（そのビットが 0）は今までどおり読める。
- 試験用のビルド時の注入（既定はなし）：`NETGD_B7_SDERR_N=N`（N 回目ごとの窓の読み込みを失敗させる。奇数回目は 1 回だけ＝読み直しで救う、偶数回目は 3 回＝**本物の再初期化**で救う、8 回目ごとは全部＝以前どおり完了なし）、`NETGD_B7_STOP_AT=N`（DMA の読みが N 回終わったところで ab 7 で止める。電源投入の起動だけ）、`NETGD_B7_STOP_ALL=1`（毎回の起動で止める＝上限の確認）。
- 根拠：コミット eabdd4d7（psload）、50dcafb9（スタック）、08f6701d（復帰のリセット）、91f539e2（SD の復帰）、40c2287f（psmodel）。試験：psload 366（+12：`tests/b7rob.rs`）、tools/pinfind 211（+1、25 skip）。ビルド：製品 `b4,resident` と `b4` の両方。
- 大きさ：製品のイメージ 99,328 → **102,400 B**（上限 114,176 B、残り 11,776 B）。.data 844 B（同じ）、.bss 3,164 → 3,204 B、スタックの確保 8,280 → 8,240 B。注入つき（`SDERR_N`）は 102,912 B。
- ELF / OGF（コミットしない、`tools/pinfind/out/`）：`fwimage.py --layout 16k seal` → `build --target 2e --format 3`。
  - `NETGD-b7v13.OGF`（製品、フォルダ 01、NOP auto、sha256 `000ec585fc4ce9d9…`）、`b7v13-app.elf`
  - `NETGD-b7v13s.OGF`（`NETGD_B7_SDERR_N=50`、sha256 `74671bc08f399cef…`）
  - `NETGD-b7v13r.OGF`（`NETGD_B7_STOP_AT=30`、sha256 `cefd4736bb891bd0…`）
  - `NETGD-b7v13c.OGF`（`NETGD_B7_STOP_AT=30 NETGD_B7_STOP_ALL=1`、sha256 `855867c8dd914abe…`）
  - 作り方（`mcu/netgd` で）：`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 NETGD_BUILD_TAG=b7v13s NETGD_B7_SDERR_N=50 cargo build --release --no-default-features --features b4,resident` → 上の 2 つの `fwimage.py`。
- **実機の試験（ユーザー向け）**。入れ替えはどれも SD のルートの `NETGD.OGF` を置き換えて電源を入れる（自動更新、R211）。**SD の接点を触る・カードを抜く試験はしない**（誤りは注入で起こす）。毎回 RTT を見る（見られなければ `psmodel --b4-prev` でフラッシュ 0x9FF00 の記録）。
  - **T1 製品 b7v13**：GDmenu → ゲーム（例：Crazy Taxi）を 20〜30 分、途中でゲーム中のリセットを数回、ボタンでの切替も 1 回。テレビは b7v12 と同じに動くこと。RTT：`PF b4 b7 v13 rec_n=0 ... sderr_n=0 stop_at=0`、要約ごとの `PF b4 rec stk_used=…`（**stk_free が 1,500 B 以上**を期待。最大はフォルダの切替の直後）、`sd_retry=0 sd_reinit=0 sd_lost=0 rst_n=0`。`PF b4 rec sd` の行は出ないこと。
  - **T2 `b7v13s`（SD の注入、50 回ごと）**：同じくゲームを 10 分ほど。RTT：`PF b4 rec sd fail ... inj=true`、`PF b4 rec sd reinit ok=true hc=true bus4=true hz=24000000 ms=…`（ms は 200 未満を期待）、`PF b4 rec sd end ... ok=true`。8 回目ごとの注入は `ok=false`：テレビでは最大約 10 s 止まって続く（BIOS がリセットして読み直す）。要約の `sd_saved` が増え、`sd_lost` は注入の 1/8。**だめな形**：`PF b4 rec sd reinit ok=false`、ゲームが 30 s 以上止まる、`PF b4 stop`。
  - **T3 `b7v13r`（30 回目の読みで ab 7、1 回だけ）**：GDmenu からゲームを起動（30 回目の DMA の読みはゲームのロード中のはず）。RTT：`PF b4 rec inject stop ab=7 done=30`、`PF b4 rec reset ab=7 trip=0 n=1 max=3 dir=NN`、MCU が起動し直して `PF b4 prev ... end=0x06000700`、`PF b4 b7 v13 rec_n=1`、`PF b4 rec boot n=1 max=3 dir=NN`、`PF b4 up`。**テレビで見ること**：止まっている時間（約 1.5 s の見込み）、そのあとゲームが続くか・BIOS の画面に戻るか・固まるか。これが b7v13 で一番分からないところ（ゲームの GD ドライバがドライブの消えた 1.5 s をどう扱うか）。LED は止まりの点滅にならないこと。
  - **T4 `b7v13c`（毎回の起動で止める）**：T3 を 3 回くり返したあと 4 回目は以前の止まり：RTT `PF b4 stop ab=7`、`PF b4 end ... gpbr4=0x4c463442`、LED は止まりの点滅。電源を切って入れ直すと `rec_n=0` でふつうに起動すること（GPBR4 は電源で消える）。`psmodel --b4-prev` の記録は「stop: ab=7」、GPBR4 at boot は「recovery reset 3 of 3」。
  - **T5**：製品 `NETGD-b7v13.OGF` に戻す（T1 と同じ確認を短く）。
- 信頼度：区分と状態機械・上限・記録はホストの試験で確認。ファームはビルドだけ。**実機は未確認**：応答中の再初期化の時間と成否、復帰のリセットのあとゲームが続くか、スタックの実測値。
- 関連：`common/psload/src/{b7rob,b4}.rs`、`common/psload/tests/b7rob.rs`、`mcu/netgd/src/{b4,b4_card,b4_srv,sdcard,main}.rs`、`mcu/netgd/Cargo.toml`、`tools/pinfind/psmodel.py`、`docs/research/ag16k-b7-plan.md` §2.8。

- **Sonnet の書き込み前レビュー**：OK（必須なし。細目：`rec_of` が RSTC_SR を先に読むので URSTS が記録から落ちる、WDT・NRST をはさむと上限を数え直す抜け道、tick 経路の記録は FW_TRIP）。
- **実機（2026-12-04）**：試験の版は詰めた OGF（`fwimage fill`）にして BBA（T1〜T3）と SD（T4・T5）で入れ替えた。**T1 製品 b7v13**（BBA、0x4EB10601、「Installed」）：Crazy Taxi を約 10 分、ゲーム中のリセット数回。止まり・再起動・SD の読み直しはすべて 0、平均 1,727 KiB/s、スタックの使用は最大 5,020 B（余り 3,216 B）。**T2 `b7v13s`**：注入 2 回とも救った（`sd fail … inj=true` → `sd reinit ok=true hc=true bus4=true hz=24000000 ms=118` → `sd end ok=true … ms=122`、`sd_lost=0`）。初期化のし直しを通る道でもスタックの使用は 4,996 B（余り 3,232 B）。ゲームは止まらない。8 回目ごとの「救わない」注入は試験の時間内に来なかった。注入のあとは CMD17 に落ちたまま（`fallback=2218`、設計どおり）。**T3 `b7v13r`**：フォルダ 151（細切れの Crazy Taxi）のロード中に ab=7 を注入 → 記録に「recovery reset 1 of 3, folder 151」、次の起動は 1,040 ms で最初の CD_READ に答え、**ゲームはそのまま続いた**（ドライブが約 1 s 消えても BIOS は読み直す）。**T4 `b7v13c`**（毎回止める）：GDmenu では DMA の読みが 5 回で注入まで届かず、ゲームで 2 回の回復（1 of 3、2 of 3）のあと Dreamcast がコマンドを出さなくなり止まった（本体は応答できる状態のまま、3 回目・上限の止まりまでは届かず）。短い間に続く回復には BIOS・ゲームがついて来ない、と分かった。上限の数え方はホスト試験で確認済み。**T5** 製品 b7v13 に戻した（0x84000〜 一致）、ゲームも問題なし。今の実機は常駐部 resident-dev3 ＋ b7v13。

### R215 B8：BBA 経由で SD カードにファイルを書く（設計 A、`NETGD_B4_SDW=1` の試験ビルド）（Opus）

- 担当：Opus（設計の詰め・ファーム・ホスト試験・FPGA シミュ・Dreamcast 側・文書）。ブランチ build/netgd-b4（push しない）。実機・probe-rs・SD カードには触れていない。設計と試験計画：`ag16k-b8-bba-sdwrite-plan.md`。
- 問い：ユーザーの決定（2026-12-04、設計 A）どおり、v55r のデバイス 1 を鍵つきの ARM の間だけ SD カード全体の ATA ディスクにして、Dreamcast（netgd-recv、FatFs + KOS g1ata）が FAT32 にファイルを書けるようにする。製品は変えない。
- 結論：
  - 純粋部 `psload::sdw`：`E0 10` ARM（鍵 `NGSW`、無通信のタイムアウト）、`11` DISARM、`12` VERIFY（範囲の CRC-32、連鎖）、`13` INFO（48 B）、VERSION bit 5（0x20）。デバイス 1 の計画（LBA28/48、範囲、CHS は ABRT）、IDENTIFY の語（`NetGD SD`、DMA なし）、許可リスト（MBR と隙間、VBR と控え、ボリュームの外、`NETGD.BIT`・`NETGD.OGF`・マウント中のイメージの領域）、セッション（数、VERIFY の連鎖）。
  - ファーム：`b4_sdw.rs`（副命令とデバイス 1）、`b4_card.rs`（容量、許可リストを FAT から作る：表は `NETGD.BIT` の CRC 表を再利用、CMD25 / CMD18、地図の破棄）、`b4_bus.rs`（デバイス 1 のスロットは ARM の間だけ）、`b4_srv.rs`（ループに組み込み：タイムアウト、DC_RSTn で終わり、デバイス 1 の SRST は消すだけ、ボタンと `52` の切替は断る、停止で終わり、要約）。書き込みはコマンドごとに CMD25 1 つ、ブロックが FIFO に揃ったら次の DRQ を先に上げる。どの出口でも CMD25 を閉じる。
  - 行：`PF b4 sdw arm|end|w|r|verify|refused|cmd|sum`（`w` に kbps と card / host の us）。
  - Dreamcast 側（netgd-recv）：`FW_CAP_SDW` のファームでは BEGIN の代わりに ARM、INFO で armed を確かめてからデバイス 1 に触る（KOS の `g1_ata_scan` は待ちの上限が無い）、スレーブの BSY を 3 s だけ見る、G1 バス保護の解除（netgd-ogfput と同じ）、`/pc/` は 16 KiB、各ファイルをファームの VERIFY で確かめる（連続でないものは G1 で読み戻し）、INFO の拒否数、どの出口でも DISARM と `NGD:RESET`・画面のリセットの指示。電源断用ビルド `TEST_PAUSE_AT`。
- 大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096）：製品（SDW なし）102,400 B のまま（コードは同じ、defmt の文字列番号 23 バイトだけ違う）。`NETGD_B4_SDW=1`：**112,640 B**（上限 114,176、残り 1,536 B）、.data 844 → 900、.bss 3,204 → 3,260、SRAM1 は同じ。スタックの確保は約 112 B 減（R214 の実測なら余り約 3.1 KB、SDW の道の水位は未測定）。
- 根拠：コミット 0a08e484（psload::sdw）、e6f19caf（配線）、31e74e00（サービス）、083cc5f8（FPGA シミュ）、netgd-recv と文書のコミット（この項の後）。KOS g1ata：`C:\DreamSDK\opt\toolchains\dc\kos\kernel\arch\dreamcast\hardware\g1ata.c`（`g1_ata_scan` に SRST は無く IDENTIFY を無期限に待つ、`g1_ata_write_lba` は各セクタの前に BSY の解除だけを待ち誤りを返さない）。
- 試験：psload `tests/sdw.rs` 12 件（psload 全体通過）、FPGA シミュ 45 件（既定・ag16k の両方、+1 `secondary_pio_write_pipelined`）、netgd-recv 59 件（+5：`TestSdw` 4、`TestSdwPowerLoss` 1）、netgd-menu・netgd-t2 のホスト試験（netgd-recv のソースを使う）。KOS ビルド：`netgd-recv.elf`（DreamSDK R4、警告なし）。
- 信頼度：ホスト試験とシミュで確認。**実機は未確認**（KOS g1ata とデバイス 1 のフロー制御、速さ、CMD25 の実際、電源断）。
- Opus による検証：自分の実装。Sonnet の書き込み前レビューは未実施（書き込み前に依頼すること）。
- 未決：FAT・ディレクトリの書き込みは照合しない（G1 のビット化けは VERIFY で見えない）、tick 経路の復帰リセットが CMD25 の途中に来た場合、製品に入れると残り 1.5 KB。
- 関連：`common/psload/src/sdw.rs`、`common/psload/tests/sdw.rs`、`mcu/netgd/src/{b4_sdw,b4_srv,b4_card,b4_bus,b4_ogf,b4}.rs`、`mcu/netgd/Cargo.toml`、`fpga/amaranth/test.py`、`tools/netgd-recv/`（`src/{fwctl,recv_core,ngfs,ngblk,dev_kos,fwxfer_kos,main,plat_kos}.c`、`test/`、`README_ja.md`）、`docs/research/ag16k-b8-bba-sdwrite-plan.md`。

### R216 R215 の書き込み前レビュー（Sonnet）の指摘の修正：取り出し中の FIFO の消去、ARM 中の CD-DA、細目（Opus）

- 担当：レビュー Sonnet（書き込み前、結論「まだ OK ではない、必須 2 点」）、修正 Opus。ブランチ build/netgd-b4。実機には触れていない。SDW のビルド（`NETGD_B4_SDW=1`）だけの問題で、製品には無関係。
- 必須 1：`b4_sdw.rs` `write1` で、FIFO の量を確かめた後、256 語を取り出している間に SRST・DC リセット・新しいデバイス 1 のコマンドが FIFO を消すと、空の FIFO を読んだ語がそのまま CMD25 で許可された LBA（FAT・ディレクトリ）に書かれうる。→ 取り出しの後、SD に送る前に `gone1`（コマンド番号と RESET_SEEN）を見て、変わっていればそのブロックは送らずに CMD25 を捨てる（how=1、完了なし）。コアは新しいコマンドとリセットのたびに FIFO を消し、番号か RESET_SEEN が必ず変わる **[コード]** `ide_device.py`（`fifo_clear`）。
- 必須 2：ARM の後に CD_PLAY / 再開を受けると、`check()` の中の `au_pump` が CMD25 の開いている間に CMD18 を出しうる。→ (a) ARM 中は `Ev::Start` / `Ev::Resume` を断る（再生を止めて CHECK 5/24/00、`PF b4 cd play refused: sdw armed`）、(b) ARM 中は `au_pump` を呼ばない。
- 細目：netgd-recv は ARM が通って INFO が答えないとき DISARM してから終わる。DC リセットは `srst` の中で（ARM 中は）すぐ `health` を見てセッションを終える（最大 `HEALTH_MS` 遅れていた）。LBA48 の 65536 セクタの書き込みは計画で ABRT（CMD25 のブロック数は 16 ビット、ホスト試験を追加）。
- 大きさ：製品（SDW なし）102,400 B のまま（`run_inner` が 4 B 違うだけ、ほかのコードは同じ）。`NETGD_B4_SDW=1`：**113,152 B**（上限 114,176、残り 1,024 B）、.text 105,864、.data 900、.bss 3,260。
- 成果物（コミットしない）：`tools/pinfind/out/NETGD-b8sdw2.OGF`（詰めた 114,688 B、sha256 `671a1aedaad4a36b…`、`NETGD_BUILD_TAG=b8sdw2`）、`b8sdw2-app.elf`。`tools/netgd-recv/netgd-recv.elf`（sha256 `6a4626c5a4207c18…`）。b8sdw1 は使わない。
- 試験：psload 全体（`tests/sdw.rs` 12 件）、netgd-recv 59 件、FPGA シミュは変更なし。
- 信頼度：コードとホスト試験。実機は未確認。Sonnet の再レビューが必要。
- 関連：`mcu/netgd/src/{b4_sdw,b4_srv}.rs`、`common/psload/src/sdw.rs`、`common/psload/tests/sdw.rs`、`tools/netgd-recv/src/recv_core.c`、`docs/research/ag16k-b8-bba-sdwrite-plan.md`。

- **実機（2026-12-04、R215/R216 の T1）**：`NETGD-b8sdw2.OGF` を BBA 更新で入れた（「Installed」、末尾 0x4384aef7）。`netgd-send prepare gd_b0hello/disc.gdi --job H:\netgd\dc1 --slot 160`（Windows の Python で。msys の Python はドライブ付きの道を扱えない）、dc_run で `netgd-recv.elf`。**デバイス 1 が実機で初めて動いた**：ARM → 6 ファイル（1,043,967 B）を `NGD:DONE 0001 ok`・`NGD:FINISH ok`、`PF b4 sdw end=1 wr_cmds=195 wr_sec=2166 rd_sec=62868 refused=0 io_err=0`、ファイルごとの VERIFY はすべて ok（2.2 MB/s）。ドライブのカード書き込みは `wr_kbps=1224`（card_us の大半）、全体は `rate≈37 KB/s`（`/pc/` 読みか KOS g1ata の PIO が律速、未切り分け）。リセット後 GDmenu にフォルダ 160 が出てカラーバー。PC で 6 ファイルとも元とバイト一致（`DISC.GDI` は大文字・`NETGD.MF` が増える、日付は 1998-12-02＝KOS の時計）、他のファイルの一覧・ハッシュは前と同じ、chkdsk 問題なし。残り：全体の速さ（1 GB で数時間）、T2〜T4。

### R217 BBA → SD 書き込みの速さ：`/pc/` の stdio、マウントの FAT 全走査、時間の内訳（Opus）

- 担当：Opus（分析・netgd-recv・netgd-send・文書）。ブランチ build/netgd-b4（push しない）。実機・probe-rs・SD カードには触れていない。ファームは変更なし（b8sdw2 のまま）。
- 問い：R215/R216 の T1（1 MB で約 49 s：マウント 21 s + 37 KB/s）を速くする。
- 結論（分析、`ag16k-b8-bba-sdwrite-plan.md` 11.1）：
  - 書き込みの律速は **`/pc/` の読み**。KOS の dcload ファイルに fstat が無く newlib の FILE バッファが 1 KiB、`fread` 16 KiB が dcload の読み 16 回になり、dc-tool-ip の `send_data` は `-f` なしで転送ごとに 25 ms 待つ → 約 37 KB/s（T1 の値と一致）。b4 側の card / host 時間はわずかで、KOS g1ata の PIO も律速ではない。
  - マウントの 21 s は `scan_fat`（FAT 約 30,500 セクタを 2 回読み、1.65 MB/s）。
- 変更：
  - `xport_pc.c`：ソースは `open`/`read`（stdio を通さない）。SD 書き込みセッションの読みは 256 KiB（`iobuf` 256 KiB）。
  - `ngfs.c`：速いマウント `ngfs_mount_fast`（FSInfo の空き数を見積もりに、FAT は読まない。妥当でなければ全走査）、連続領域の表の遅延走査（「次の空き」から 256 セクタずつ、ランをつなぐ、1 周で完全、あふれたら stale）、`ngfs_exact_free`、claim は必要なセクタだけ読む、`ngfs_scan_sectors`。`recv_core.c`：SDW では既定で速いマウント（`ng_cfg.fast_mount=-1`、`fullscan.req` で 0）、見積もりが必要量 + 16 MiB + 1 GiB（`est_margin_mib`）未満・確保途中の CKP があれば数えてから判定、`NGD:TIME session …` と put ごとの `NGD:TIME <番号> …`（prep/alloc/open/src/crc/dev/ckp/ui/verify/commit、KOS は `timer_us_gettime64`）、MOUNT・HELLO に `free_src=`。`ngblk.c`：FNV 照合の無いセッションは 1 コマンド 256 セクタ。
  - netgd-send：`estimate.py`（区間ごとの見積もり）、`prepare` が 2 行出す、`collect` が `NGD:TIME` を「time: …」で表示。`tools/netgd-recv/test/make_big_gdi.py`（試験用の大きい GDI、コミットしない）。
- 見積もり（128 GB）：T1 の 1 MB 約 5 s（以前 49 s）、100 MB 約 3 分（以前 約 47 分）、1 GB 約 30 分（以前 約 8 時間）。律速はカードの CMD25 1.2 MB/s、`/pc/` 約 3.5 MB/s、VERIFY 2.2 MB/s。`-f` で約 1 割速い。
- 試験：netgd-recv 64 件（+5 `TestFastMount`：大きな FAT で mount 0 セクタ・put の読みコマンド 316（全走査 690）、FSInfo が壊れていれば全走査、漏れたクラスタで ENOSPC、開始点をまたぐランをつなぐ（つながないと失敗することも確認）、確保中の電源断の再開で数え直す。`TestSdw` のビット化け試験は `--read 16384` でコマンド番号を保つ）、netgd-menu 105 件、netgd-t2 46 件、netgd-send 110 件（+2）。KOS ビルド：`netgd-recv.elf`（DreamSDK R4、警告なし、text 358,304 / bss 826,496）。
- 成果物（コミットしない）：`tools/netgd-recv/netgd-recv.elf` = `tools/pinfind/out/netgd-recv-r217.elf`（sha256 `2dd4090e7c678139…`）。
- 信頼度：分析はコード（dc-tool-ip・KOS・newlib の振る舞い）と T1 の数字の一致から。速さは**推測**（実機未測定。計画 11.4）。
- 未決：`/pc/` と書き込みの重ね合わせ（残り約 2 割）、LBA48 の大きいコマンド、速いマウントを F6 / メニューにも使うか。R216 の実機記録の `--job H:\netgd\dc1` は改行に化けている（正しくは `H:\netgd\dc1`）。
- 関連：`tools/netgd-recv/src/{xport_pc,ngfs,recv_core,ngblk,main}.c`、`src/{ng,ngfs,recv_core}.h`、`test/{run_tests.py,test_host.c,make_big_gdi.py}`、`README_ja.md`、`tools/netgd-send/netgd_send/{estimate,job,__main__}.py`、`tests/test_netgd_send.py`、`docs/research/ag16k-b8-bba-sdwrite-plan.md` 11。

- **実機（2026-12-04）**：b8sdw2 のまま、`netgd-recv-r217.elf`（2dd4090e…）で 96 MiB の合成 GDI（`make_big_gdi.py`、gd_b0hello のトラック 05 を伸ばしたもの）をフォルダ 161 へ。`NGD:MOUNT … fat_sectors=0 ms=6 free_src=fsinfo`、`NGD:TIME 0001 total_ms=139367 src_kibps=3594 dev_kibps=1731 dev_cmds=958 verify_kibps=2179 rate_kibps=705`（見積もり 2 分 51 秒に対し 2 分 19 秒、`-f` なし）、`NGD:SDW end … refused=0 io_err=0`。リセット後 GDmenu から起動してカラーバー。PC で 6 ファイルとも元とバイト一致、他のファイルの一覧は前と同じ、chkdsk 問題なし。T1 の 37 KB/s から書き込み部分は約 29 倍、1 GB は約 25 分の見込み。

### R218 BBA の SD 書き込みを製品へ：SDW を既定でオン、詳しいログを `NETGD_B4_DIAG` の後ろへ、R217 のレビューの指摘（Opus）

- 担当：Opus（ファーム・netgd-recv・ビルド・文書）。ブランチ build/netgd-b4（push しない）。実機・probe-rs・SD カードには触れていない。
- 問い：R215〜R217 で実機確認した SD 書き込み（96 MiB を 2 分 19 秒、バイト一致、chkdsk 問題なし）を製品に既定で入れたい。SDW ありの 113,152 B は上限 114,176 B まで残り 1,024 B しかない。残り 4 KB 以上にできるか、診断を失わずに。
- 結論：
  - **ログの呼び出しを削るだけで 4,096 B 減った**。新しいビルド時の指定 `NETGD_B4_DIAG=1|0`（既定 0）と `diag!`（`src/b4.rs`）で、詳しい行（CD_READ ごとの `PF b4 r` / `rt`、要約の `sdl` / `sdt` / `tp`、`sd early` / `sd host` のレジスタ一覧、ボタンの窓の途中の行、音声の `au pad` / `fmt` / `ev` / `grp`、起動時の `b7 v4` / `b7 v5` / `b6 v6` / `wdt` / `boot port` / `c1` / `ini found` / `ini keys`、SDW の最初の 16 件の `sdw r` / `w` / `cmd`）を製品から外した。エラー・停止の行、起動の記録、`PF b4 x`、`sum` / `sdm` / `map` / `rec`、`sdw end` / `sum` / `arm` / `verify` / `refused`、`ogfw` は残す。版の行は 1 行（`PF b4 v5 … tag= rec_n= … sdw= diag=`）。defmt の文字列はフラッシュに無いので、効くのは呼び出しの場所と引数の準備のコード。
  - **SDW を既定でオン**（`NETGD_B4_SDW` 未指定でオン、`=0` で外す）。デバイス 1 は今までどおり ARM の間だけ。
  - プロファイル `release-z-hot-s` は 93,184 B まで減るが、CD_READ の道の関数にも opt-level z の取り出し（`OUTLINED_FUNCTION_*`）と別のインライン化が入る（逆アセンブルで確認）。安定版 Rust には関数ごとの `#[optimize]` が無いので道だけを s に残せない。実機で測るまで採らない。依存を z・本体を s にすると逆に 114,176 B（LTO で悪化）。`panic-probe` は b4 では使われていない。
- 大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096、上限 114,176 B）：

| ビルド | イメージ | 残り | .text | .data | .bss |
|--------|----------|------|-------|-------|------|
| 変更前 SDW なし（b7v13） | 102,400 | 11,776 | 95,176 | 844 | 3,204 |
| 変更前 SDW あり（b8sdw2） | 113,152 | 1,024 | 105,864 | 900 | 3,260 |
| **変更後 既定＝SDW あり（b7v14）** | **109,056** | **5,120** | 101,784 | 900 | 3,204 |
| 変更後 `NETGD_B4_SDW=0` | 98,304 | 15,872 | 91,512 | 844 | 3,148 |
| 変更後 `NETGD_B4_DIAG=1`（SDW あり / なし） | 113,152 / 102,400 | 1,024 / 11,776 | 105,856 / 95,176 | 900 / 844 | 3,260 / 3,204 |

- netgd-recv（Sonnet の R217 レビューの should-fix 2 件）：`ngfs.c` `lazy_add` は広げた項目を触れる項目がなくなるまで合わせる（開始点の直前のかたまりが両側に触れる場合。新しいホスト試験は直す前に失敗することを確認）。`xport_pc.c` `src_open` は 2 GiB を超える再開位置で lseek の届くところ（64 KiB の倍数）まで進め、残りを 256 KiB ずつ読み捨てる（以前は 0 から 8 KiB ずつ）。範囲は `ng_pc_seek_max`（ホスト試験は `--seekmax`）。ホスト試験 66 件（+2）すべて通る。DreamSDK でビルド、警告なし。
- 速さへの影響：製品のプロファイルは今までどおり `release`（s）。CD_READ の道から消えたのは読みごとの RTT の 2 行だけ。
- 成果物（コミットしない、`tools/pinfind/out/`）：`NETGD-b7v14.OGF`（詰めた 114,688 B、イメージ 109,056 B、sha256 `e352aad1f5b5eeeb…`）、`b7v14-app.elf`（`b85570a781c604dc…`）、`netgd-recv-r218.elf`（`7bbece6ac4f2915e…`、`tools/netgd-recv/netgd-recv.elf` と同じ）、`netgd-recv-pause100000.elf`（`c0275ff03f84875f…`、書いたセクタ 100,000＝96 MiB のジョブのデータの約半分で `NGD:PAUSE`）。作り方は計画 §12.4。
- 実機の確認の試験（ユーザー向け）：計画 §12.5（T2 普段の遊び・CD 音声・ボタンの切替、T4 書き込みの途中の電源断 → 普通に起動 → chkdsk → resume で完走、T6 96 MiB を `-f` でもう 1 回）。
- 信頼度：大きさは測定、ホスト試験は確認済み。実機は未確認（b7v14 は未書き込み）。Sonnet の書き込み前レビューを推奨。
- 根拠：コミット ab094b27（ファーム）、a8d70c5e（netgd-recv）。
- 関連：`mcu/netgd/src/{b4,b4_srv,b4_card,b4_cdda,b4_sdw}.rs`、`mcu/netgd/Cargo.toml`、`tools/netgd-recv/src/{ngfs,xport_pc}.c`、`tools/netgd-recv/test/{run_tests.py,test_host.c}`、`docs/research/ag16k-b8-bba-sdwrite-plan.md` §12、`README.md` §8。

- **実機（2026-12-04、製品の確認）**：b7v14（`NETGD-b7v14.OGF` e352aad1…）を BBA 更新で入れた（0x4EB10601、末尾 0x1ba03f66）。**T2**：Crazy Taxi を数分・ゲーム中のリセット・CDDA テスト・ボタンでの切替、すべて問題なし。**T4**：`netgd-recv-pause100000.elf` で 96 MiB をフォルダ 162 へ、49,862,143 B で `NGD:PAUSE` → 電源断 → 普通に起動（GDmenu）。`prepare --mode resume` で r218 を走らせ `NGD:RESUME 0001 file=6 offset=41943040`（8 MiB の確認点まで戻る）→ `DONE ok`、`SDW end … refused=0 io_err=0`、`total_ms=101535`。リセット後フォルダ 162 がカラーバー。PC で 6 ファイルともバイト一致、`NETGD.CKP` は残らない、他のファイルは前と同じ、chkdsk 問題なし。T6（`-f` での再計測）は未実施。

### R219 NetGD ツール一式（netgd-mgr・netgd CLI・GUI・MCP）の最初の実機試験

- 2026-12-04、b7v14 の実機、dcload-ip から `netgd start`。直した点：(1) 001e0986 BBA の立ち上げを netgd-menu の nm_net（R175 の手順）に（savemgr 流の fs_dclsocket が PC の ARP を待ち続けて止まった）、(2) e9eaaac8 G1 のバス保護の解除を起動の最初に割り込み止めで（別スレッドの画面描画が BIOS フォントを読み、ROM の読み順が崩れて E0 03 が届かなかった）、(3) 57ed2ba4 KOS の poll() をやめ非ブロッキング＋1 ms 待ちに、HTTP keep-alive・PUT は 16 KiB、フォントを RAM に（poll とBBA 受信スレッドのロック順で全体が固まった疑い、5 KB/s は R175 の窓の更新なし）。
- 結果：ARM・statfs（114.6 / 119.0 GiB）・ls・mkdir・mv・ファイルの PUT（2 MiB を 3.2 s、約 635 KiB/s）・イメージ送信（gd_b0hello → 163、照合 OK）・get（NETGD.BIT がバイト一致）・VMU の一覧とバックアップ（A1、13 ファイル、コピー禁止の印）。保護：/NETGD.BIT・/NETGD~1.BIT（alias）・/NETGD.OGF・/01/DISC.GDI・/01 の削除、/01 の改名、/NETGD.OGF への上書きはすべて拒否。X 長押しで PC を解除→次の接続が持ち主に。GUI（PySide6）が接続して SD 木・空き・鍵の印・VMU を表示。MCP（Claude Code のユーザー設定に netgd を登録、NETGD_MCP_ROOTS=H:/netgd-test）で netgd_status・sd_list・vmu_list が動き、sd_delete /NETGD.BIT は拒否。GUI のセッション終了→DC リセット→GDmenu からフォルダ 163 がカラーバー。固まりなし。
- 残り：ゲーム名を IP.BIN から、VMU の年が「19fe」、MCP のエラーの日本語が化ける、終了後の画面の案内が目立たない、GUI が自動で接続しない、CLI の rm は標準入力の y を読まない（-y は可）、VMU への書き込み（A ボタン）は未試験、単体起動（CDI）は未。

### R220 R219 の残り（DC 側）：ゲーム名、VMU の年、終わりの画面、単体起動の CDI と自分のフォルダ、Sonnet のレビュー（Opus）

- 担当：Opus（netgd-mgr・vmu-workbench の savemgr・疑似 DC・文書）。レビュー：Sonnet（8529ddef・463c5480・f0ae20d、「実機に出してよい、6 点を直す」）。PC 側（`tools/netgd`）は別の担当（3b533135）。実機では何も確かめていない。
- 問い：R219 の実機で残った DC 側の点を直す。(1) GDmenu の一覧と同じゲーム名を PC に見せたい、(2) VMU の年が「19fe」、(3) セッション終了後の案内に気づかない、(4) 単体起動（CDI）と自分のフォルダの保護。
- 結論：
  - **ゲーム名**：`GET /api/sd/title?path=` と `GET /api/sd/ls?titles=1` を追加（`src/mgr_title.c`）。IP.BIN（GDI は LBA 45000 のデータトラック、無ければデータのトラック 3。CDI は最後のセッションの最初のトラック＝ファームの `cdi.rs` の `boot_track`）の題名・品番・版・日付・地域、無ければ `name.txt`。フォルダの中身の CRC で変化を見る 256 フォルダのキャッシュ（マウントのたびに捨てる）。壊れた `.gdi`／CDI は名前なしで 200。8 KiB を超える `.gdi` は切れた最後の行を使わない。トラック 3 だけを見る netgd-menu の `nm_gdi_track3` では mksdcard の 06（低密度に音声 3 本で高密度が track 5）が取れなかったので、LBA 45000 を優先する解析を別に書いた。
  - **VMU の年**：KOS の `vmufs_dir_fill_time`（`kernel/arch/dreamcast/fs/vmufs.c:70-71`）は世紀を `dec_to_bcd(tm_year/100)+0x19`（2000 年代は 0x1a）、年を `dec_to_bcd(tm_year-100)`（2000 年より前は負の数：1998 年 = 0xfe）で書く。RTC が未設定の 1998 年なら「19fe」。savemgr の `vc_decode_timestamp`／vmu.js の `decodeTimestampParts` がこれと 2 進数の日時を直して読み、読めなければ `null`（vmu-workbench f0ae20d）。レビューの指摘で、BCD の年が 1980〜2099 の外で 2 進数なら範囲に入るときは 2 進数（2 進数の 1998 = `13 62` が BCD で 1362 になる）（fd43d79）。netgd-mgr の写しも同じ版に。
  - **終わりの画面**：`POST /api/session/end` の後と、書いた後にセッションを失ったとき、画面全体を赤にして「RESET THE / DREAMCAST NOW」（BIOS フォント 3 倍）と「Dreamcast をリセットしてください」（BIOS フォントのかな・カナ 2 倍、JIS 0x2472 などを起動時に RAM へ）、理由・手順・持ち主の PC・最後の E0 の失敗。PC がまた ARM するまで出し続け、VMU の許可待ちのときだけ普通の画面。
  - **単体起動**：b4 には GDmenu が起動したフォルダを答えるコマンドが無い（`E0 13` INFO・`52 00` VERSION・`fwctl.h` を確認）。そこで目印 `NETGD-MGR.TAG` のあるルート直下のフォルダをガード G5 で守る（`guard.self_folders`、`self` はその先頭）。`make cdi` は `mkdcdisc -N`（約 6 MB、IP.BIN の題名 `NETGD MANAGER` は CDI の offset 1,413,512 = 最後のセッションの最初のトラック + 8 で確認）と、SD に写すフォルダ `build/sd/netgd-mgr/`（CDI・`name.txt`・目印）を作る。
  - **レビューの指摘への対応**：目印の探索がフォルダごとの `f_stat`（毎回ルートを先頭から探す）で O(n²) → ルートを 1 回読み、各フォルダは `f_readdir` 直後の FatFs の窓にある SFN エントリの開始クラスタから開く（FatFs 0.15 の内部：`dir_next` はクラスタの境目でしか窓を動かさない。動いたら `winsect` の不一致で分かり、その 1 個だけ `f_stat`）。ホストのテスト（1 KiB クラスタ、43 フォルダ）で 42 個がクラスタから、1 個が `f_stat`。目印が 32 を超えたら `self_overflow` で変更を全部断る（`self_unknown`）。目印は API では作らせない（`reason: "tag"`：PUT・名前変更の先・mkdir・イメージのファイル。一度置くと消せなくなるため）。
- 根拠：`tools/netgd-mgr/src/mgr_title.c`、`src/mgr_guard.c`（`mgr_guard_find_tagged`）、`src/mgr_ui.c`（`end_banner`）、`src/plat_kos.c`（`mgr_plat_banner`）、vmu-workbench `dc/savemgr/vmucore.c`（`vc_decode_timestamp`）。テスト：`make -f Makefile.host test`（単体 339、ファザ 200,000 × 8 対象、HTTP 22）、`tools/netgd` の unittest 230、vmu-workbench `npm test` 120（`savemgr-http.test.js` の後始末の EPERM は Windows のファイルの掴み：小テストは 11 件とも通る）。KOS の ELF と CDI は `build.ps1 -Cdi` で警告なし。
- 信頼度：ホストのテストで確認済み。実機は未確認。
- 実機で見ること：終わりの赤い画面とかなの行、6 MB の CDI が GDmenu から起動するか、単体起動での `guard.self_folders` と `403 self`、`ls?titles=1` の実際のゲームの名前と大きな CDI の初回の時間、KOS 製のセーブの日時、ARM のログの `NETGD-MGR.TAG: n folder(s); x opened at their cluster, y by path`。
- 関連：`docs/design/netgd-manager.md` §4・§9.2・§11.1・§13・§15、`tools/netgd-mgr/README_ja.md`、`tools/netgd/tests/fake_dc.py`。

- **実機（2026-12-05）**：dcload から新しい netgd-mgr。`netgd ls --titles /` で IP.BIN の題名（01 GDMENU、02 DCLOAD-IP BBA 192.168.10.2、16 CRAZY TAXI、17 MARVEL VS. CAPCOM 2、テスト GDI 各種）。VMU の日付は「19fe」だったもの（KOS で書かれた自作のセーブ数件）が 1998-11-27 に。`netgd send netgd-mgr.cdi --slot 170` で小さな CDI（5.9 MiB）を 12.8 s で SD へ（照合 OK）。`NETGD-MGR.TAG` の PUT は設計どおり 403 tag。`netgd end` で画面全体が赤の「RESET THE DREAMCAST NOW」。リセット後 GDmenu からフォルダ 170 を起動 → `netgd-mgr 0.1.0 (standalone)`、net_init 4,149 ms、ARP 52 ms、PC から info・df（ARM）・end が動いた。TAG が無いので `guard.self` は既定の /01 のまま（170 は保護されない：TAG は PC で SD に置く必要がある）。

### R221 netgd-mgr の仕上げ：PC から入れた自身のフォルダの目印（install-mgr）、書かなかったセッションの終わりの画面、画面の幅、VMU 書き込みの実機試験の手順（Fable）

- 担当：Fable（`tools/netgd-mgr`・`tools/netgd`・`docs/design/netgd-manager.md`）。ファーム（`mcu/**`・`common/**`）には触れていない。実機では何も確かめていない（R220 の実機の指摘 4 点への対応）。
- 問い：(1) `netgd send netgd-mgr.cdi --slot N` で入れたフォルダには `NETGD-MGR.TAG` が無く、単体起動しても守られない。目印は API で作れない決まり（R220）のまま、安全に付ける道は。(2) `ls`・`df` だけで終えたのに赤い「RESET」が出る。下の 2 行が画面の右で切れる。(3) VMU 書き込み（A ボタン）の実機試験の準備。
- 結論：
  - **目印**：`POST /api/sd/selftag?path=/NN[&remove=1]`（仕様 §9.3）と `netgd install-mgr [cdi] [--slot N]`／`--untag /NN`。DC が「ルート直下・ガードで変更できる・`.cdi` ちょうど 1 つと `name.txt`／`NETGD.MF` だけ・その CDI の IP.BIN の題名が `NETGD MANAGER`・目印つきフォルダが 32 未満」を確かめ、**DC の A**（「全部許可」でも省略しない）のあとで大きさ 0 の目印を作る。A の後にも同じ検査をもう一度（待つ間に中身が変わったら付けない）。単体起動ならその場で G5 に入る。`remove=1` も A。普通の PUT・名前変更・mkdir・イメージでの `tag` の拒否はそのまま。捨てた案：DC のパッドで「自分のフォルダ」に付ける（b4 は起動したフォルダを答えないので、題名でカード全体を探すことになり、複数あると選べない）、PUT + A（どのフォルダにも付けられる）。
  - **終わりの画面**：赤い全画面は `reset_required`（この起動で 1 回でも書いた）のときだけ。書いていなければ普通の画面に `SD session closed (nothing written, no reset)`、`POST /api/session/end` の `message` も「no reset is needed」。書いた後に失ったときは今までどおり赤。
  - **画面の幅**：実機で切れた行は 55 文字の状態の行を 50 文字で切っていたもの（描画は 50 文字 × 12 px、x = 16〜616）。全部の行を 50 文字以下に：決まった文を書き直し（赤い画面の 5 行、`ready:`、目印が多すぎるときの行、心拍の行は要求数と秒を下 4 桁）、長さが決まらない行は `mgr_ui_wrap`（空白で折る／`..` で切る）。許可の画面は残り秒を別の行にし、質問を 2 行に折る（`Overwrite on VMU a1 file ABCDEFGHIJKL (200 blocks)?` + 残り秒は 57 文字で、今までは単語の途中で折れていた）。ホスト版が 50 文字を超える描画を数え、テストが 0 を確かめる。
  - **VMU**：許可の流れ（`mgr_vmu.c` → `mgr_approval_external` → A で `vmuplat_commit`、B／60 秒で `vmuapi_deny`）を読み直した。savemgr 側の時間切れも 60 秒で、ほぼ同時に切れる（59.9 秒の A は `403 expired` になるだけで書かれない）。直したのは画面だけ。`netgd vmu copy SRC DST [NAME...]` を CLI に足した（コピー禁止の拒否を実機で見るため。API は前からある）。手順は `tools/netgd/hwtest/vmu-write-test.ps1`（バックアップ → push を B／無回答／A → 一覧 → 重複の拒否 → 削除を B／A → push + 書き戻し → SHA-256 の比較 → コピー禁止の拒否）。疑似 DC で最後まで通した。
- 根拠：`tools/netgd-mgr/src/mgr_sd.c`（`api_sd_selftag`）、`src/mgr_ui.c`（`mgr_ui_wrap`・`end_banner`）、`src/mgr_session.c`、`tools/netgd/netgd/{client,ops,cli,launch,msg}.py`、`tools/netgd/tests/fake_dc.py`（`r_selftag`）。テスト：`make -f Makefile.host test`（単体 422、ファザ 200,000 × 8、HTTP 25：本物の `netgd-mgr.cdi` での selftag と、書かなかったセッションの終わりを含む）、`tools/netgd` の unittest 242。KOS の ELF と CDI は `build.ps1 -Cdi` で警告なし。
- 信頼度：ホストのテストで確認済み。実機は未確認。
- 実機で見ること：(a) `netgd ls /`・`netgd df` → `netgd end`：赤くならず `SD session closed (nothing written, no reset)`、PC は「SD には書いていません」。(b) 何か書いて `end`：赤い画面の下の 5 行が切れずに読める。(c) `netgd install-mgr --slot N`：A の画面が 2 行で読める、B で目印なし、A で `NETGD-MGR.TAG`、リセット後に GDmenu から起動して `guard.self_folders` に `/N`、`rm -r /N` が `403 self`。ゲームのフォルダへの `selftag` は A を出さずに `not_mgr`。(d) `hwtest\vmu-write-test.ps1 -Slot a1`（捨ててよい VMU）。
- 関連：`docs/design/netgd-manager.md` §3.4・§5.3・§7・§9.2・§9.3・§13・§14、`tools/netgd/README_ja.md`、`tools/netgd-mgr/README_ja.md`。

- **実機（2026-12-05、01:25 のビルド、dcload の下、ファームは統合ビルド b8i-v7n）**：書かずに `end` → 赤くならない（OK）。`install-mgr --slot 175`：CDI の送信は OK、**selftag の許可は DC の画面に質問が出ないまま時間切れ**（a1。2 回目の a2 は PC が「A を押して」と出して 1 秒ほどで時間切れ。`GET /api/approvals/a2` は `expired`・`no answer on the Dreamcast within 60 s`）。SD 側の許可（`GDEMU.ini`、64 を超える削除）と VMU の許可は今まで実機で試していないので、許可そのものが実機で初めて。
- **調べたこと（原因は特定できていない）**：時間切れを出すのは作業スレッドの 1 か所だけ（`mgr_ms() - t0 > 60000`）。KOS 版の逆アセンブルで `t0` の位置（148）と比較（`cmp/hi 0xea60`）は正しい。`mgr_ms()` は KOS の `timer_ms_gettime64`（TMU2。読み方は割り込みと競合しない作り、TMU2 を触るコードはこのプログラムに無い）。ホスト版に本物の CLI（keep-alive、`/api/events` の待ち）で `install-mgr` を流すと、質問は出て 60 秒で切れる（再現しない）。残る説明は (a) 実機で `mgr_ms()` が戻る／飛ぶ（符号なしの差なので、1 ms でも戻れば即時に切れる）、(b) 画面のスレッドが質問を描けていない、(c) 202 の応答が PC に届くのが遅い、のどれか。どれもコードからは確かめられない。
- **直したこと**：60 秒を「質問が画面に出ていた時間」で数える（画面のスレッドが描くたびに足す。1 回に最大 1 秒、戻りは 0）。時計が戻っても飛んでも、画面が止まっても、60 秒見せる前には切れない。出せないまま 300 秒で切る。時間切れの `message` と `GET /api/approvals/{id}` に、画面に出ていた秒数・描いた回数・最初に描くまでの ms・待った秒数・時計の差・戻り／飛びの回数を入れた（次の実機で (a)〜(c) のどれかが分かる）。VMU の許可も同じ（セーブマネージャ自身の 60 秒は 360 秒にし、その時計は戻らないようにした）。ホストのテスト：時計を 32 ビットの折り返しの 3 秒前から始め、10 分戻し、1 時間進め、画面を 30 秒止めても質問が残り、画面に 60 秒出たところで切れる。画面が一度も描かなければ 300 秒（単体 437）。以前の式では戻り・飛びで即時に切れる。
- **次の実機で見ること**：`install-mgr` で質問が出るか。出ずに切れたら PC のエラーの括弧の中（`on the screen N s in M frames, first after K ms; waited W s; clock C ms, steps back B, forward F`）と DC の 5 行目（`aN expired: shown Ns, M frames`）。`M = 0` なら画面が描いていない、`B`／`F` が 0 でなければ時計、`first after` が大きければ応答か画面の遅れ。

- **実機（2026-12-05、96712b4f）**：`install-mgr --slot 176` で質問が出て、A で `NETGD-MGR.TAG`、176 からの単体起動で `guard.self_folders ["/176"]`、`rm -r /176` は `self` で拒否（OK）。新しい不具合：(1) 動作中に A2 へ挿した 2 個目の VMU が 10 秒たっても `present: false`、(2) その VMU を A2 に挿したまま GDmenu から起動すると黒い画面のまま（ping も無い）。抜くと普通に起動。
- **原因（コードから。実機では未確認）**：netgd-mgr の VMU のコードではなく KOS 2.3 の maple。`kernel/arch/dreamcast/hardware/maple/maple_irq.c` の `vbl_autodet_callback` は、拡張ソケット（unit > 0）の機器がデバイス情報に答えない（`MAPLE_RESPONSE_NONE`）とき、切り離すだけで `scan_ready_mask` を立てず次の機器も調べない。コントローラは「A2 に何かある」と言い続けるので、ポート A の最初の探索が終わらず、`kernel/init.c` が `main()` の前に呼ぶ `maple_wait_scan`（`thd_poll(..., 0)`＝無期限）が戻らない → 画面を初期化する前で止まる（黒い画面、ネットワークなし）。同じ理由で、動作中に挿しても KOS がデバイスを作らない → `present: false`。netgd-mgr が起動時に VMU を読む箇所は無い（`store_poll` は `maple_enum_dev` を見るだけ）。その VMU が maple に答えない理由（故障・互換品）は分からない。
- **直したこと**：(a) `main_kos.c`：KOS の初期化フラグが指す `maple_wait_scan` を、2 秒で終わる自前の待ちに差し替え（ELF の `maple_wait_scan_weak` が `mgr_maple_wait_scan` を指すことを確認）。(b) VMU の抜き差しの監視を画面のスレッドから作業スレッドへ（VMU を読む間 store の鍵が取られ、画面とパッドが数秒止まっていた。これは R221 の「質問が出ない」の説明の候補でもあるが確かめていない）。(c) 画面 18 行目に `VMU: A1 B1! (!=bad)`。(d) vendored の `store.c` は直していない：偽の maple（`test/fake_kos/kos.h`、`test/test_store.c` 27 項目）で、答えない VMU は 3 回の読みで `ST_ERR_READ`（present・読めない）、128 ブロックしか答えないカードは 131 回で止まる、雑音は読めて未フォーマット、書けない VMU は 3 回で `ST_ERR_WRITE`、差し替えは書かない、を確かめた。HTTP テスト 26（誰も聞かなくても 0.5 秒以内に抜き差しのイベント、読めない VMU は `readable: false`／`503`、画面の行）。
- **残ること**：maple に答えない VMU は KOS が見えないので、一覧にも画面にも出ない（起動を止めないだけ）。vmu-workbench の savemgr 本体（`dc/savemgr/main.c`）と netgd-menu・netgd-recv も同じ KOS の待ちを持つ（今回は触っていない）。
- **次の実機で見ること**：その VMU を A2 に挿したまま 176 から起動 → 2 秒ほど遅れて普通の画面とネットワーク。18 行目の `VMU:` の行。普通の VMU を動作中に抜き差し → 行と `netgd vmu ls` が 1 秒以内に変わる。VMU を読んでいる間（最初の `netgd info`）も画面の心拍 `U` が進む。
- **実機（2026-12-05、1ee48b3d、VMU 書き込み試験 `hwtest/vmu-write-test.ps1 -Slot a1`）**：答えない VMU を A2 に挿したままでも起動は止まらない（OK）。A2 は 2 個目の VMU も見えず、本体の A2 ソケットの接触と見て A1 で試験。A1 への抜き差しは検出（OK）。試験は ALL STEPS PASSED：書く前のバックアップ、A で書き込み、重複は `exists` で質問なしに拒否、B で削除拒否、A で削除、A で push と restore、試験後の VMU は手順 1 の吸い出しとバイト単位で一致（SHA-256 一致）。手順 10（コピー禁止）は対象のセーブが無く未実施。
- **手順 2 と 3 の結果が入れ替わって見えた件**：手順 2（B）が時間切れ（60 s 表示・231 フレーム）、手順 3（待つ）が「B で拒否」。時刻で照合すると、試験の開始が 13:06:46、手順 2 の時間切れが約 13:07:50、ユーザーの「B を押した」が 13:08:36 で、B は手順 3 の質問の間に押されていた（手順 2 の質問の 60 秒に間に合わなかった）。ファームと netgd-mgr の不具合ではない（パッドは 20 ms ごと、押した瞬間だけで答える）。スクリプトは両方とも終了コード 1 を受け入れていたので気づけなかった：`Invoke-Netgd` が出力を残し、`Expect` に出力の文（`denied on the Dreamcast` / `no answer on the Dreamcast`）の照合を足し、各手順の開始時刻を出すように直した。


### R222 Redump の cue/bin を変換なしで SD から出す（`discimg::cue`、b4 のマウント、netgd-mgr の題名）（Fable）

- 担当：Fable（ブランチ `feat/cue-bin`、worktree `H:\OpenGDEmu-wt-cue`）。Opus・Sonnet の検証：まだ。実機では何も確かめていない。
- 問い：利用者は Redump の GD-ROM のダンプ（cue/bin）を PC で GDI に変換してから SD に置いている（`netgd-images` の `cue2gdi.py`）。b4 が cue/bin をそのまま出せるか。ほかの形式（MDS/MDF、CCD/IMG/SUB、ISO、CHD）は入れる価値があるか。フラッシュの残り（R218 で 5,120 B）に収まるか。
- 結論：
  - **cue/bin は入れた（既定で有効、`NETGD_B4_CUE=0` で外せる）。** フォルダに `.GDI` も `.CDI` も無く `.CUE` があれば、それを GD-ROM として出す（順番は GDI → CDI → CUE。今までのカードの動きは変わらない）。GDmenu のフォルダ走査（`folder_has_image`：`52 81`／`52 82`／ボタン）も `.CUE` のフォルダを「イメージあり」と見る。
  - **写し方は GDI への変換と同じ表を、ファイルを書き換えずに作る。** Redump の GD の cue は、ファイルがディスクの上に順に並ぶ（最初のファイルが LBA 0、`REM HIGH-DENSITY AREA` の後の最初のファイルが LBA 45000）。トラックは `INDEX 01` から始まり、ファイルの中でその前にあるセクタ（`INDEX 00` のプリギャップ：音声は 2 秒＝150、最後のデータトラックは 3 秒＝225）は飛ばす。つまり各トラックは「ファイルの `INDEX 01 × 2352` バイト目から、ファイルの終わり（同じファイルに次のトラックがあればその `INDEX 00`、無ければ `INDEX 01`）まで」。b4 のトラック表（`HDisc`／`FILES` の (クラスタ, 大きさ, オフセット)）は CDI のためにすでにファイル内オフセットを持っているので、CD_READ・CD-DA・TOC・REQ_SES・断片化（`ChainMap`、R213）・SD 書き込みの許可リスト（R215）の道は**一切変えていない**。プリギャップの FAD はどのトラックにも属さない（GDI に変換したときと同じ）。
  - **パーサ**（`common/discimg/src/cue.rs`、純粋・`no_std`）：`FILE "名前" BINARY`（引用符つき・なし）、`TRACK nn AUDIO | MODE1/2352 | MODE1/2048`、`INDEX 00/01 mm:ss:ff`（分は 99 を超えてよい）、`PREGAP`（ファイルに無いセクタ：以降が後ろへずれる）、`REM HIGH-DENSITY AREA`。大文字小文字を区別しない。空行・`\r\n`・タブ・UTF-8 の BOM・知らない行（`CATALOG`・`FLAGS`・`ISRC`・`TITLE`・ほかの `REM`）は飛ばす。1 ファイルに複数トラック（単一 bin）も可。断るもの（`Error::Parse`）：`MODE2/*` などほかのモード、`WAVE` などほかのファイル種別、`POSTGAP`、`INDEX 01` の無いトラック、ファイルに収まらないトラック、1 ファイルに 2 種類のセクタ長、トラックなし。ファイルが無ければ `Error::Read`（b4 では r=16、`ESC_TRK`：GDI のトラック欠けと同じ）。ファイル名の扱い（長さ 128、0x80 以上のバイト）は GDI と同じ。
  - **`REM HIGH-DENSITY AREA` の無い cue（CD の cue）は出さない**（r=3）。パーサは `CueInfo.hd=false` で通すが、b4 は GD-ROM の形（セッション 2 つ・領域 2 つ固定）でしか cue を写していない。CD の cue を CD-ROM として出す（CDI の道に載せる）のは次の候補。
  - **cue の大きさの上限**は GDI と同じ窓（5 セクタ＝11,760 B）。Redump の名前（約 70 字）で 1 トラック約 170 B、b4 の上限 64 トラックで約 10.9 KB。
  - **netgd-mgr**（`tools/netgd-mgr/src/mgr_title.c`）：フォルダの題名（`/api/sd/title`・`ls?titles=1`）が `.cue` も見る（`kind:"cue"`、順番はファームと同じ GDI → CDI → CUE）。IP.BIN は `REM HIGH-DENSITY AREA` の後の最初のデータトラックの `INDEX 01` から。`mgr_sd.c` の再帰削除は `.CUE` も記述子として先に消す。
  - **手を入れていないもの**：PC 側 `tools/netgd`（`send` は `.gdi`／`.cdi` だけ。cue の送信はファイル一覧の作り直しが要り、小さくない）、`tools/netgd-menu`（`nm_scan.c` の種類と題名）、旧い主ファームの道（`mcu/netgd/src/gdi.rs`・`ide.rs`、6.0 の製品では使っていない）。カードリーダーで cue/bin のフォルダを SD に写せば、ファームと GDmenu・netgd-mgr の題名は動く。
- 大きさ（`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features b4,resident`、上限 114,176 B）：

| ビルド | 使用 | イメージ | 残り |
|---|---|---|---|
| 前（48a1e057） | 108,740 B | 109,056 B | 5,120 B |
| R222（cue あり、既定） | 110,884 B | **111,104 B** | **3,072 B** |
| R222 `NETGD_B4_CUE=0` | 108,900 B | 109,056 B | 5,120 B |

  +2,144 B（パーサ本体は `card::gdi` にインライン展開されて約 1.1 KB、`nums`／`msf`／`dec`／`kw` 316 B、`Sink::find`／`push` を分けた分）。**残り 3,072 B は少ない。** 次に何か入れるときの候補：(a) cue を `NETGD_B4_CUE=0` で外す、(b) `release-z-hot-s`（R218：93 KB まで減るが CD_READ の道のコードも変わるので実機で速さを測ってから）、(c) ログの文字列ではなくコード側の重複（`ogf_check` と `on_card`、R212 の案）、(d) cue のモードを `AUDIO`／`MODE1/2352` だけにする・`PREGAP` を外す（合わせて約 150 B）。
- スタック：マウントの道（`card::gdi` → 名前の検索 `fat::lookup`）の深さは、GDI で約 1,968 → 2,240 B（+272 B：`gdi` のフレーム 1,140 → 1,220 B と、インラインだった `push`／検索が関数になった分）、cue で約 2,144 B（逆アセンブルの `sub sp` から）。確保は約 8.2 KB。実機では `PF b4 rec` のスタックの水位で確かめる。
- 根拠：`common/discimg/src/cue.rs`、`mcu/netgd/src/b4_card.rs`（`Sink`・`gdi`・`folder_has_image`）、`mcu/netgd/src/b4.rs`（`CUE`）、`H:\DC\netgd-images\src\cue2gdi\cue2gdi.py`（変換の規則）、Flycast `core/imgread/cue.cpp`（`REM HIGH-DENSITY` で FAD 45150、`StartFAD = ファイルの先頭 + INDEX 01`、ファイル内オフセット `INDEX 01 × セクタ長`：動作の確認だけ、コードは写していない）。テスト（合成の cue と大きさだけ。イメージのバイトは使っていない）：`common/discimg` `cargo test`（186、うち `tests/cue.rs` 14：Redump の並び、GDI への変換と同じ表、`\r\n`・BOM・タブ・大文字小文字・余分な行、引用符なしの名前、単一 bin、`PREGAP`、`MODE1/2048`、CD の cue、欠けたファイル、断る 33 通り、名前の長さ、シンクのエラー）、`common/psload` `cargo test`（`tests/run6h_cue.rs` 2：cue から作った `HDisc` と GDI に変換した `HDisc` で TOC・REQ_SES・形式・全 FAD のトラックと読むバイト位置が同じ）、`tools/netgd-mgr` `make -f Makefile.host`（単体 351、ファザ 200,000 × 8 対象。Python の HTTP テストは走らせていない）。ビルド：製品 `b4,resident`（cue あり・なし）と既定（4E）`cargo check --release`。netgd-mgr の KOS のビルドはしていない。
- 信頼度：ホストのテストで確認済み。**実機は未確認**（マウント、起動、CD-DA、読みの速さ、GDmenu の一覧）。Redump の実物の cue は手元のテストに使っていない（合成のみ）ので、実物で `PF b4 trk` の行を見ること。
- ほかの形式（純正が受けるのは GDI・CDI・CCD+IMG+SUB・MDS+MDF・ISO：`docs/research/gdemu6-and-parity.md`。純正は cue/bin を受けない）：
  - **CD の cue/bin**（`REM HIGH-DENSITY AREA` なし、自作ソフトや MIL-CD）：パーサはそのまま使える。CDI の道（`hdisc_cdi`、セッション）に写す 300〜500 B。Redump の複数セッションの印（`REM SESSION 02`）の扱いを決める必要がある。価値：中（CDI があれば足りる）。
  - **ISO**（2048 B のデータ 1 トラック）：数百 B。純正は自作ソフト用に受ける。価値：小。
  - **CCD+IMG+SUB**：`.ccd` は INI の文章（`[Entry n]` の `Point`・`PLBA`・`Control`・`Session`、`[TRACK n]` の `MODE`・`INDEX`）、`.img` は 2352 B の生の 1 ファイル。CD の形式で GD-ROM の高密度領域は書けないので、用途は MIL-CD。CDI の道に写して 1〜1.5 KB。価値：小。
  - **MDS+MDF**：`.mds` は 2 進の表（88 B のヘッダ、セッション、80 B のトラック項目にモード・セクタ長・開始セクタ・ファイル内オフセット）。約 1 KB。価値：小（今この形式で持っている人は少ない）。
  - **CHD**：ハンクごとの伸長（zlib・LZMA・FLAC）とハンクの表が要る。フラッシュ（残り 3 KB）にも RAM・読みの時間にも入らない。**やらない**（PC で GDI か cue/bin に戻す）。
  - 勧め：今回の cue/bin まで。残りのフラッシュは CD の cue か ISO を 1 つ入れられる程度で、どれも利用者から求めがあってから。
- 実機で見ること（ユーザー）：
  1. 新しい `NETGD.OGF`（このブランチの製品ビルド、111,104 B）を入れる。今までの GDI・CDI のフォルダが変わらず起動すること（GDmenu、Crazy Taxi、MvC2）。
  2. 自分の Redump のダンプ（`.cue` と全部の `.bin`）を**変換せずに**そのまま番号つきフォルダ（例 `20`）へ写す。同じゲームの GDI 変換版を別のフォルダ（例 `16`）に残しておく。GDmenu の一覧の作り直し（一覧に載るか）も見る。
  3. GDmenu から `20` を起動。RTT の `PF b4 trk` を全トラックぶん控える：`found=true`、`lba`・`count` が GDI 版（`16`）と同じ、`off` が音声で 352800（150 × 2352）、最後のデータトラックで 529200（225 × 2352）、トラック 1・3 で 0。`PF b4 gdi r=0`。
  4. 起動してタイトルまで・ゲーム中の読み込みの時間を GDI 版と比べる（同じはず：読みの道は同じ）。CD-DA の鳴るゲーム（MvC2 など）で曲の頭が欠けない・ずれないこと。
  5. `.bin` を 1 つ消したフォルダで r=16（`ESC_TRK`）、`.cue` だけ CD のもの（`REM HIGH-DENSITY AREA` なし）で r=3 になり、GDmenu に戻れること。
  6. `PF b4 rec` のスタックの水位、`PF b4 sum`／`sdt`（fallback・trips が増えていないこと）。
  7. netgd-mgr（KOS で作り直してから）：`netgd ls --titles /` に cue のフォルダの題名が出ること。
- 関連：`README.md` の現状の表、`docs/research/gdemu6-and-parity.md`、R213（長い名前・断片化）、R218（大きさ）。

### R223 読みの速さ：1 セクタの時間の内訳、SD の先読み（`NETGD_B8_RD=v7` / `v7n`）、実機 A/B の準備（Fable）

- 担当：Fable（ブランチ `feat/read-speed`、ワークツリー `H:\OpenGDEmu-wt-speed`、48a1e057 から）。Opus の検証：なし。番号はユーザーの指定（R221・R222 はこのブランチには無い）。
- 問い：大きな読みの平均 1,630〜1,727 KiB/s（純正 約 2,279 KiB/s）を純正に近づける。SD と引き取りの重ね合わせ、チャンクごとの CRC、SD → FPGA の直接 DMA、48 MHz、CMD18 の大きさ、コマンドごとの固定費を評価する。
- 詳しくは [read-speed-r223.md](read-speed-r223.md)（内訳の表、案ごとの判断、実装、見込み、大きさ、A/B の手順）。
- 内訳（実機の記録 `tools/pinfind/out/r213-ct-rtt.txt`、b7v6、24 MHz、Crazy Taxi の 32 セクタの読み、`PF b4 rt`）：1 本 33.3 ms（1,920 KiB/s）＝ SD 16.4（49 %）+ 押し込み 5.56（17 %）+ 引き取り待ち 5.94（18 %、ほぼ全部が中の CRC）+ 待ちの外の CRC 5.25（16 %）+ その他 0.18。1 チャンク（8,160 B）3.70 ms、1 セクタ 1.04 ms。SD の 1.82 ms/チャンクのうち線の上は 0.68 ms で、約 1.1 ms は CMD18 1 本の固定費（どの段かは未測定）。
- 分かったこと：
  1. **窓の 2 面目は要らない**（§2.1 の「窓を 2 面に」は不要だった）。チャンクは arm の時点で全部 FPGA の FIFO にある（押し込みの後にレベル = n を確かめている）ので、arm の直後から窓は空いている。
  2. **DMA 読みの CRC は何も守っていない**。行き先は RTT の `PF b4 x crc=` と `PF b4 r`（DIAG のビルド）だけで、`psmodel --b4 --gdi` の照合用。ホストにもフラッシュの記録にも行かない。
- 実装（どれもビルド時の `NETGD_B8_RD`、**既定は `v6` = 今までどおり**）：
  - `v7`：arm の直後に次のチャンクの窓を読む（`b4_card::win_prefetch` = 速い道の `win_load`。失敗したらループの頭で今までどおり `win_load_rec`、DMA off、R214 の復帰つき）。次があるチャンクの CRC は押し込みの片（510 語）ごとに DMAC が動いている間に計算（`b4_bus::push_with`）、最後のチャンクは v6 と同じ。CRC の値は同じ。
  - `v7n`：`v7` で DMA 読みの CRC なし（ログは 0、`psmodel` は `rd=v7n` で照合を飛ばす）。
  - 押し込みは DMA off の間だけ・レベルの確認・完了の出し方は変えていない。先読みの間 SMC には触らない。H_START / H_STALL は先読みの終わりから数える。PIO の読み・CD-DA・SD 書き込み（R215）・ChainMap（R213）は触っていない。
  - 計測：DIAG のビルドの `PF b4 sdt` に `c18= blk= ph_sum=[NOTBUSY, データ, XFRDONE, CMD12]`（CMD18 の固定費がどの段か）。起動の行 `PF b4 v5` に `rd=`（`v5` と出ていた道は `v6` と出る）。
- 見込み（実機未確認、上の実測から）：32 セクタの読み v6 33.3 ms → v7 約 27.7 ms（約 2,310 KiB/s）→ v7n 約 22.3 ms（約 2,870 KiB/s）。Crazy Taxi の 1ST_READ 717 セクタ 696 ms → 約 600 ms / 約 465 ms。v7 が伸びないのは CRC（170 µs/片）が DMAC（85 µs/片）の 2 倍かかるため。
- 見送り：SD → SMC の直接 DMA（押し込みは 17 %、2352 B のヘッダ抜きができない）、FPGA の CRC（ビットストリームの変更）、48 MHz（線の上の 0.34 ms/チャンクだけ、b4 に入れると 2〜3 KB、6.0 の線は 24 MHz まで）。**次の候補**は CMD18 を開いたままチャンクをまたぐ読み（固定費の約 1 ms/チャンク）で、`ph_sum` の実測を見てから。
- 大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096、上限 114,176）：製品 v6 109,056（変わらず、使用 108,740 → 108,868）、v7 109,568（残り 4,608）、v7n 109,056。RAM は同じ（.data 900、.bss 3,204、SRAM1 15,656）。読みの道の枠は 332 → 348 B（v7）/ 340 B（v7n）。DIAG + SDW + v7 は 114,176 ちょうど（空き 28 B）。
- 根拠：`cargo test`（psload）382 件（+4：`tests/b7.rs` `rd_mode_parse`・`rd_next_window_cases`・`rd_pipeline_pushes_the_image_in_every_mode`・`rd_pipeline_failed_read_ahead_is_read_again`）、discimg 172 件、`tools/pinfind` unittest 211 件（skip 25）。ビルド：製品 3 通り、DIAG 3 通り（SDW あり / なし）、`NETGD_B7_SDERR_N=7` + v7、`--features b4` + v7、`NETGD_B7_RD=v4`、主ファームの `cargo check --release`。`NETGD_B7_RD=v4` + v7 と `NETGD_B8_RD=v8` はビルドエラー。FPGA 側の「arm のまま空」は `fpga/amaranth/hw/ide_device.py:528-547`（レベルが 1 バースト未満なら DMARQ を出さない）を読んだだけで、v55r の実機では未確認。
- 成果物（コミットしない、`tools/pinfind/out/`、`NETGD_B4_DIAG=1 NETGD_B4_SDW=0`）：`NETGD-b8rd6.OGF`（v6、sha256 a4be0f5e…）、`NETGD-b8rd7.OGF`（v7、1337df70…）、`NETGD-b8rd7n.OGF`（v7n、f5020286…）と各 `-app.elf`。
- 実機で見ること（[read-speed-r223.md](read-speed-r223.md) §7）：3 つを同じカード・同じ手順（GDmenu → Crazy Taxi、できれば MvC2 と CD-DA のあるゲーム）で。`PF b4 rt cnt=717` / `cnt=32`、`PF b4 tp`、`PF b4 sdt`（`trips=0`、`ph_sum`）、`sdm fallback=0`、`rec stk_used`、v6 と v7 は `psmodel --b4 --gdi` の CRC の照合が全部 PASS。
- 信頼度：内訳は実機の記録（確認済み）。実装はホストテストとビルドまで。**速さの見込みと実機での動作は未確認**。
- 関連：R205〜R210、R213〜R215、`ag16k-b7-plan.md` §2.1、`common/psload/src/b7.rs`、`mcu/netgd/src/b4_srv.rs`・`b4_card.rs`・`b4_bus.rs`・`b4.rs`、`tools/pinfind/psmodel.py`。

### R224 b4 の CD_READ のいろいろな読み方：17 セクタ以上の PIO、MSF、生セクタ・ヘッダ・サブヘッダ・Form 2、プリギャップ、CD_READ2（Fable）

- 担当：Fable（調査・実装・ホストテスト・試験プログラム・文書）。レビュー：Sonnet の書き込み前レビュー（コミット 2bf97879 まで、「書き込んでよい」、追加の依頼は下の追記）。実機では何も確かめていない。ブランチ `feat/cdread-variants`（`build/netgd-b4` 48a1e057 から。worktree `H:\OpenGDEmu-wt-cdread`）。
- 問い：b4 の CD_READ は FAD 指定・ユーザーデータ 2,048 B・PIO 16 セクタまで・1 トラックのデータの中だけだった（計画 §2.6）。実際のソフトは何を使うか、純正は何を返すか。価値の順に足す。
- 調査：
  - **KallistiOS**（`H:\DC\KallistiOS-VN`）：`kernel/arch/dreamcast/hardware/cdrom.c:288-322` `cdrom_change_datatype` が BIOS の「セクタの形」を決める（`sector_part` = 0x2000 データ部 / 0x1000 全体、`track_type` = CD-XA のディスクなら 2048・それ以外 1024、`sector_size`。2,352 のときは全体・型 0）。読みは `cdrom_read_sectors_ex`（`:438` PIOREAD、`:360` DMAREAD）で、パケットを組むのは BIOS。`fs/fs_iso9660.c:832` はファイルの連続部分をセクタ数そのままで 1 回に頼む（`thissect`）。→ KOS のソフトが出すバイト 1 は `0x24`・`0x28`・`0x10`、**PIO でも 17 セクタ以上が普通に出る**（今までは 5/24/00）。`sector_part`・`track_type` の値がバイト 1 の上位にそのまま入る点は、BIOS の記録（`0x24`・`0x28`）と値の形（0x2000 >> 8 = 0x20、0x0400 >> 8 = 4）からの推測。
  - **BIOS**：GD-ROM は `30 24`、MIL-CD は `30 28`、どちらも DMA（`ag16k-ps-f0-bios-trace.md` の CD_READ の行 `30 28 ...` / `30 24 ...`、`ag16k-b4-alternatives.md:60`、R24）。型なし `0x20` は BIOS も KOS も出さない（gdprobe と Linux の `gdrom.c` が出す、R24）。
  - **Flycast**（`H:\DC\ref\flycast` e88b0ce、`core/hw/gdrom/gdromv3.cpp:751-770`・`:361-367`）：CD_READ と CD_READ2 は同じ処理で、数の場所だけ違う（0x30 = バイト 8〜10、0x31 = バイト 6〜7）。MSF は 2 進数（分 × 60 × 75 + 秒 × 75 + フレーム）。セクタの長さは 2,048 が基本、ヘッダ + サブヘッダ + データで型 3 のとき 2,340、`other`（0x1_）か型 1（CD-DA）のとき 2,352、ほかの選択は警告を出して 2,048。CD_SCAN は未実装（`:1015`）。
  - **純正 GDEMU 6.0**（既存の記録の読み直し）：`0x10` = 2,352 B（GDI・CDI、R119）、型の検査 5/64/00（R119・R144）、音声は `0x20`・`0x10` で 2,352 B（R144）、Form 2 のセクタは `0x20` で 2,324 B（R120）、プリギャップは 0 で長さはそのトラックのセクタと同じ・CDI の Mode 2 は 2,324（R176・R179・R181）、隙間とリードアウトは 5/21/00（R174）、長さちょうどの DMA は 32 の倍数でなくても終わり、書かれる範囲は 32 B 単位（R183・R191）。MSF・CD_READ2・ヘッダ / サブヘッダの選択・型 1 / 3 / 5 は**測っていない**。
  - **gdprobe の PIO**：PACKET のバイト数の上限に 0x800 を書く（`gdraw.c:60`）。純正はこれで 2,352 B のセクタを返している（ブロックの切り方は記録に無い）。
- 結論（実装、価値の順）：
  1. **PIO の 17 セクタ以上**：上限を 65,535 に（`cdrd::MAX_SECTORS_PIO_X`）。道は今までの `data_in`（1 セクタ 1 ブロック）。
  2. **MSF 指定**：FAD に直すだけ。
  3. **生セクタ 2,352・ヘッダ 4・サブヘッダ 8・Form 2 の 2,324・型 3 の 2,336 / 2,340・それらの組**、**音声トラックのセクタ**：1 セクタ = 生セクタの中の連続した範囲（`cdrd::lay`、表は計画 §2.6）。2,336 B 格納は同期 + ヘッダを作る、2,048 B 格納はデータとヘッダだけ。
  4. **プリギャップからの読み**：0 のセクタ + トラックのセクタ（純正の XPRE1・XPRE2 と同じ長さ）。**型なしで Form 2 のセクタ**（CDI の postgap など）は 2,324 B。
  5. **CD_READ2**：CD_READ と同じ（数はバイト 6〜7）。純正は未調査、Flycast と同じ読み方。
  6. PIO のバイト数の上限がセクタより短いとき：その長さのブロックに分けて送る（2,048 B の読みで上限が 2,048 未満のときも。今までは 5/24/00）。
  - **今まで読めた形は同じ act・同じ道**：`cdrd::plan_x` は `run6h::plan_h` の CD_READ の枝だけを `rd_x` に替えたもの。`rd` が通す読みは `rd_x` も同じ `HAct::Dma` / `Act::Read` を返す（ホストテスト `served_reads_are_unchanged`、GDI・CDI 2 種で 1,000 件以上）。例外は 2 つ：(a) 型なしで Mode 2（2,336 / 2,352 B 格納）のトラックは、最初のセクタの Form を 1 回読んでから同じ道へ（BIOS・KOS は型つきなので掛からない）。(b) 断り方が変わるもの（上の 1〜6 がそれぞれ 5/24/00・5/64/00・5/21/00・5/20/00 だった）。
  - **ファームの作り**：新しいバッファなし。窓 10,240 B を、前 7,168 B（DMA のチャンクの組み立て）と後ろ 3,072 B（生セクタ 1 つ）に分けて使う（`b4_card.rs` `var_load`・`var_chunk`）。`VRd` が設定されている間だけ `win_load` がこの形で動くので、SD の読み直し・再初期化（b7v13）もそのまま掛かる。PIO は `data_in` に `Src::Var`、DMA は `dma_inner` がチャンクの取り方と終わり方だけ分岐（今までの読みでは分岐の条件が偽で、押し込み・待ちの順序は同じ）。
  - **DMA の 32 B に満たない末尾**：最後のチャンクを 0 で 16 語の倍数まで埋め、FIFO が空になるか、埋めた語だけが残って 2 ms 動かなければ終わりにする（`cdrd::PAD_SETTLE_US`。主ファームの R191 `DmaPadDrain` と同じ考え方）。バイト数・ヘッド・CRC には数えない。**ここは実機でしか確かめられない**（Holly が最後のバーストを全部読むか自分の長さで止まるか、DMA を切ったときに DMARQ が下がるか = `ab 11`）。
  - しなかったもの：型なしで Form 1 と Form 2 が混ざる読みのセクタごとの長さ、2,048 B 格納の生セクタ（EDC / ECC）、CD_SCAN（GOOD のまま。早送りの処理が要り「すぐ」ではない）、トラックをまたぐ読み。理由は計画 §2.6。
- 大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096、`tools/fwsize/check.py` の節から）：イメージ 109,056 → **111,616 B**（使用 108,676 → 111,588、上限 114,176、**残り 2,560 B**）。.text 101,792 → 104,400、.rodata 5,656 → 5,944、.data 900 → 904、.bss 3,204 → 3,228、SRAM1 15,656 のまま。増えた分のおよその内訳（ELF の関数の大きさの差）：`plan_x`（`plan_h` + `rd_x`）+1,100、`xchg`（`dma_inner`・`var_chunk` を含む）+400、`run_inner`（`serve`）+280、`data_in` +260、`var_load` 490、`gather` の 2 つ目の実体 300。
- 試験：
  - `common/psload/tests/cdrd.rs` 6 件（今までの読みが同じ act、17 セクタ以上・MSF・CD_READ2、選択 × 型 × 格納の表 36 行、プリギャップ、ストリームのバイト列を 2,352 / 2,336 / 2,048 B 格納の合成トラックで生セクタと照合・チャンクの大きさを変えても同じ・`discimg::atapi::raw_sector` / `mode2_raw_header` と一致）。psload の全テスト通過。
  - `tools/mksdcard/tests/test_cdvar.py` 5 件：合成イメージ 2 つ（下）、期待値、`cases.h` が生成器と一致、**ファームと同じ純粋ロジック（`common/psload/examples/cdvar_sim.rs`：`plan_x`・`resolve`・`canon`・`pieces`・`pio_block`）がイメージのファイルから作るバイト列が、Python で仕様から別に書いたモデル（`cdvar_cases.py` `expect`）と 57 件 × バイト数の上限 4 通り（0・0x800・0xFFFF・302）ですべて一致**。`test_mksdcard.py` 23 件は変更後も通過。`verify.py`（`discimg` のパーサ）で 2 つのイメージがマニフェストと一致。
  - 確かめていないもの：ファームの配線の部分（`b4_srv.rs`・`b4_card.rs` の分岐、SD の読み、FIFO・DMA の終わり方）は実機でしか動かない。B3 のハーネス（`ps-run6h`）のビルドは、この worktree に stage-0 のビットストリームが無く `build.rs` で止まるため未確認（`pinfind_run6h_dma.rs` は `HAct::Var` の枝を 1 行足しただけ）。Flycast での確認はしていない（Flycast の GD-ROM は自前の実装で、NetGD のファームは動かない。cdvar の `52 82 n` も通らない）。
- 試験の道具：
  - `python tools/mksdcard/mksdcard.py OUT --set cdvar [--dirs A,B]`：イメージ 20（GDI：2,352 B のデータ 2 本・音声・**2,048 B 格納のデータ**）と 21（CDI：2,336 B 格納の Mode 2、64〜95 番目が **Form 2**、Form 2 の postgap）。約 4.4 MB、合成データだけ。
  - `tools/mksdcard/cdvar_cases.py`：57 件のパケットと期待値（長さ・CRC-32、または断りのセンス）。`tools/cdvar/cases.h` はその出力。
  - `tools/cdvar`（KOS、DreamSDK でビルド確認、警告なし）：`52 82 n` で 2 つのイメージをマウントし、1 件ずつ PIO か長さちょうどの G1 DMA で送って `CV <件名> ... PASS / FAIL`、最後に `CV_SUMMARY`。転送は gdprobe の `gdraw.c`。
- 成果物（コミットしない、`tools/pinfind/out/`）：`NETGD-r224cd1.OGF`（114,688 B、イメージ 111,616 B、sha256 `33bc5db27c8e005d…`、`NETGD_BUILD_TAG=r224cd1`）、`r224cd1-app.elf`（`aa68b26f26be8653…`）。作り方は R218 と同じ（`NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 NETGD_BUILD_TAG=r224cd1 cargo build --release --no-default-features --features b4,resident` → `fwimage.py --layout 16k seal` → `build --target 2e --format 3 --fill`）。
- 実機の試験（ユーザー向け）：計画 §2.6「R224 の実機試験」。(1) 普段の遊び方が b7v14 と同じ、(2) cdvar が `ALL PASS`、特に埋めのある DMA（`G_RAW_DMA_1`・`_7`、`C_ANY_F2_DMA`、`C_HEAD_SUBH_DMA`）、(3) gdprobe で純正の記録と照合（任意）。
- 注意：`feat/read-speed`（R223、別の worktree）も `b4_srv.rs` の `dma_inner` と `b4_card.rs` の窓の読みを触っている。両方を取り込むときは `dma_inner` のチャンクの取り方と終わりの条件の所で手の統合が要る（先読みは `VRd` のある読みでは使わないようにする）。大きさも合わせて測り直す（残り 2,560 B）。
- **追記（同日、Sonnet の書き込み前レビュー「書き込んでよい」のあとの依頼）**：
  - ビルド時のスイッチ **`NETGD_CDRD_PAD`**（既定 1）。0 では、合計が 32 B の倍数でない DMA の読みを 5/24/00 で断る（`cdrd::PAD`・`dma_len_ok`、`rd_xp`・`act_ok_x`、`serve` は Form を見たあとにもう一度確かめる）。埋めた末尾が実機で止まり（`ab=11` など）になったときの予備。ホストテスト `pad_off_refuses_odd_dma`。
  - cdvar：`cases.h` に「何回目に送るか」の欄。新しい形の DMA 3 件を 2 回目、埋めのある DMA 4 件（`G_RAW_DMA_1`・`_7`・`C_ANY_F2_DMA`・`C_HEAD_SUBH_DMA`）を 3 回目（最後）に送る。止まったら `CV_RAN_OK`・`CV_STOPPED_AT`・`CV_NOT_RUN` に件名を出す。依頼の 7 件のうち `G_HEAD_DATA_DMA`（16,416 B）・`C_F2_DMA`（18,592 B）・`C_M2_2336_DMA`（4,672 B）は 32 B の倍数で埋めは無い（`test_late_cases` で確認）。
  - 細目：DMA の読みの `VRd::blk` はバイト数の上限によらず 0xFFFE、`serve` の最初で `card::var_set(None, false)`。
  - 大きさ：イメージ **112,128 B**（使用 111,716、PAD=0 は 111,780。上限 114,176、残り 2,048 B）。.text 104,532 / 104,584。
  - 成果物（上の r224cd1 は消して置き換え）：`NETGD-r224cd2.OGF`（PAD=1、114,688 B、sha256 `f489191c2e72aac2b139c8fd847bc6a3f6ac710876daef82de9e6961e5764f8f`）、`NETGD-r224cd2p0.OGF`（PAD=0、114,688 B、`05dfae0afffe09f3a6f0024ec061e88b42d72bf5278ead1fcb25ed52dd19b44b`）、`r224cd2-app.elf`（`bfb5e61c…`）、`r224cd2p0-app.elf`（`f43ccce9…`）。タグは `r224cd2` / `r224cd2p0`。
  - 再実行：psload 全テスト（33 組、失敗 0）、`test_cdvar.py` 6 件、`test_mksdcard.py` 23 件、`cdvar.elf` を DreamSDK で作り直し（警告なし）。
- 信頼度：調査は一次資料（KOS・Flycast のソース、純正の記録）。実装の論理はホストテストで確認済み。ファームの配線と DMA の終わり方は**実機未確認**。
- 根拠：コミット 8f807b10（ファーム・`cdrd`）、912219be（PIO のブロック分け）、ac40f34d（道具）。
- 関連：`common/psload/src/cdrd.rs`、`common/psload/src/run6h.rs`（`plan_with`・`HAct::Var`）、`mcu/netgd/src/b4_srv.rs`（`serve`・`data_in`・`dma_inner`）、`mcu/netgd/src/b4_card.rs`（`var_*`）、`common/psload/tests/cdrd.rs`、`common/psload/examples/cdvar_sim.rs`、`tools/cdvar/`、`tools/mksdcard/{mksdcard.py,cdvar_cases.py,tests/test_cdvar.py,README_ja.md}`、`docs/research/ag16k-b7-plan.md` §2.6。

### R225 b8 の統合：cue/bin（R222）・読みの速さ（R223）・CD_READ の読み方（R224）を 1 本に、フラッシュの予算に収める（Opus）

- 担当：Opus（統合・競合の解消・大きさ・ホストテスト・成果物）。ブランチ `feat/b8-integration`（worktree `H:\OpenGDEmu-wt-int`、`build/netgd-b4` の e9975aa9 から。R221 の netgd-mgr の仕上げ 22f37b28 / 6e7a0df4 / e9975aa9 を含む）。push していない。実機では何も確かめていない。
- コミット：611adacf（merge `feat/cue-bin`）、60916584（merge `feat/read-speed`）、5ca9554d（merge `feat/cdread-variants`、`dma_inner` の手の統合）、44704c93（大きさ）、この LOG。
- 競合：
  - `docs/research/LOG.md`：3 回とも判断の表の末尾の行だけ。両方の行を残した（日付順のまま）。
  - `mcu/netgd/src/b4_srv.rs` `dma_inner`（R223 の `!pre && !win_load_rec` と R224 の `var_chunk` / `pad`）：両方残し、普通の読みは `pre || win_load_rec`、変種は `var_chunk`。`b4_card.rs`（`win_prefetch` と `var_*`）・netgd-mgr の題名（R222 と R221）は自動で合わさった（中身を確認、selftag は CDI だけを数えるので CUE と干渉しない）。
- 先読み（v7 / v7n）と変種の読み（R224）の決まり：**変種（`card::var()` が Some）は `NETGD_B8_RD` によらず先読みせず、CRC も押し込みの間には回さない**（`psload::b7::next_window_v` / `crc_in_push_v`、`var` で None / false）。理由：変種のチャンクは `VCHUNK_WORDS`（3,584 語）で窓の頭に組み立て、元の生セクタは窓の末尾 `VR_AT`（3,072 B）にあり、最後のチャンクは埋めの語で終わる。`next_window` は 2,048 B の窓の割り方で、先読みの `win_load` は変種のときは `var_load`（窓の末尾）になるので、どちらも当てはまらない。CRC は v6 と同じく排出待ちの間にデータの語だけ（埋めは数えない）、`v7n` では変種でも 0。普通の読みは R223 のまま。変種のあと（`var_set(None)` で `WIN_N` = 0）の普通の読みはカードから読み直す。
- ホストテスト（psload `tests/b7.rs` +3）：`rd_variants_never_read_ahead_plain_reads_unchanged`（普通の読みは `next_window` と同じ、変種は全モード・全チャンクで None / false）、`rd_variant_stream_never_reads_ahead`（2,352 / 2,336 / 2,324 / 2,052 / 2,056 / 2,340 / 2,328 / 12 / 16 / 4 / 8 B × 1〜100 セクタ、埋めつきの最後のチャンク、CRC はデータの語だけ）、`rd_plain_after_variant_reads_the_card_again`（v7 / v7n で普通 → 普通 → 変種が窓の頭を書き潰す → 普通 → 普通、語・CRC・カードの読みが正しい）。
- 大きさ（`b4,resident`、DIR=01 NOP=auto RTT 4096、イメージ = 埋める前の OGF の中身、上限 114,176 B）：
  - 統合しただけ：**114,176 B（中身 114,084、残り 92 B）**。予定どおり（109,056 + 2,048 + 3,072）。
  - 節約（機能は何も外していない）：(1) `prev::with` の枠（割り込み止め・記録の写し・時刻・CRC・書き戻し）を `open` / `close` の 1 つにし、クロージャだけを呼ぶ所に展開（14 個の単態化の重複、約 −920 B、割り込みを止める範囲と順は同じ）。(2) `[profile.release.package.discimg]`・`gamecfg` を `opt-level = "z"`（マウント・起動時だけの GDI / CUE / CDI / GDEMU.INI の解析、−240 B）。熱い道の crate（netgd・psload・embassy-atsam3・lzma・fatmap）は `s` のまま。`bootcore`・`embedded-sdmmc` も `z` にすると逆に +84 B だったので入れない。`prev::with` を `dyn FnMut` にする案は +136 B で不採用。
  - 結果：製品 `v6` **113,152 B（中身 112,928、残り 1,024 B / 中身で 1,248 B）**、`v7n` 113,152（中身 112,988）、`v7` 113,664（中身 113,540、残り 512）、`NETGD_B4_CUE=0` 111,104、`NETGD_CDRD_PAD=0` 113,152（中身 112,976）。A/B 用の `NETGD_B4_DIAG=1 NETGD_B4_SDW=0`：v6 / v7 / v7n = 107,008 / 107,520 / 107,008。`NETGD_B4_DIAG=1`（SDW あり）はもう入らない（v6 で 3,584 B 超え）。
  - 注：中身の終わりが 512 の境目のすぐ手前だと、空の `.gnu.sgstubs`（32 B 揃え）が境目に押し出し、末尾の 4 B のために 1 ブロック増える（v7n は最初 中身 113,132 でイメージ 113,664 だった）。リンカのスクリプトは触っていない。
- スイッチ（既定）：`NETGD_B8_RD`（`v6`）、`NETGD_B4_CUE`（1）、`NETGD_CDRD_PAD`（1）は変えていない。
- 試験：psload 35 組 394 件、discimg 11 組 186 件、`tools/mksdcard` 33 件、netgd-mgr `make -f Makefile.host test`（434 checks）＋ `test_http.py` 25 件（1 skip：netgd-mgr.cdi なし）、`tools/netgd` 242 件（offscreen）、すべて成功。ファームは `b4`（resident なし）と上の組み合わせがビルドできる。
- 成果物（コミットしない、`tools/pinfind/out/`、fwimage `--layout 16k seal` → `build --target 2e --format 3 --fill`、どちらも 114,688 B、イメージ 113,152 B）：`NETGD-b8i-v6.OGF`（タグ `b8i6`、sha256 `74b01fb2441dd85c372fde43672a82032333e302cf4f9f10cda7422469fa8e21`）、`NETGD-b8i-v7n.OGF`（タグ `b8i7n`、`b2276f84e8c3660973c593a994dedd1738dd5275cec702c31a7b7234238f1973`）、`b8i6-app.elf`（`993e4fbf…`）、`b8i7n-app.elf`（`ff099a2e…`）。
- 残る危険：(1) 3 つとも実機未確認、組み合わせも未確認（特に v7n のあとの変種 DMA、埋めつきの DMA）。(2) `prev::with` の形が変わった（記録の書き方は同じはずだが、実機でリセット後の `PF b4 prev` を一度見る）。(3) `discimg`・`gamecfg` の `z` はマウントの時間をわずかに延ばしうる（未計測、読みの道には無い）。(4) 製品の残りは 1,024 B、`v7` を既定にすると 512 B。
- 信頼度：統合の論理はホストテストで確認。ファームの配線・時間は実機未確認。

### R226 統合版 b8i の実機確認（2026-12-05）

- b8i-v6（`feat/b8-integration`、cue・先読み・CD_READ の変種・管理ツールの仕上げ入り、製品の設定）を BBA 更新で入れ、Crazy Taxi がタイトルまで普段どおり。
- 速さ（DIAG ビルド、`feat/read-speed` の b8rd7 / b8rd7n、Crazy Taxi、同じカード）：1ST_READ 717 セクタ v6 696 ms → **v7 607 ms（2,362 KiB/s）** → **v7n 464 ms（3,089 KiB/s）**。32 セクタの読み 約 31 → 29.5 → 23.3 ms。大きな読みの平均 約 1,690 → 1,790 → 2,202 KiB/s（純正 約 2,279）。fallback 0、SD の読み誤り 0、stk_free 3,216 B。v7 で `psmodel --b4 --gdi` によりゲームの高密度域の読み 468 回すべて CRC 一致（先読みのデータは正しい）。
- CD_READ の変種（b8i-v7n を SD の自動更新で、cdvar をフォルダ 172 / 173（GDmenu の 25 / 26 番目）に対して）：1 回目は DMA の 17 件が `len=0` で FAIL だったが、cdvar が受信量を G1_ATA_DMA_LENGTH の残りから数えていたため（実機ではこのレジスタは減らない）。6016fff3 で直して **57 件すべて PASS**。埋めのある DMA 4 件は `ext` が 32 B に切り上げた値（2,352→2,368、16,464→16,480、6,972→6,976、48→64）で止まりなく、純正 R191 と同じ形。ファームの止まり・ab なし、stk_free 2,792 B。
- cue/bin：利用者自身の Redump の cue と bin 3 本を変換せずにフォルダ 174 へ（4 ファイルともバイト一致）。GDmenu の最後に CRAZY TAXI が出てタイトルまで進んだ。

### R227 起動前の maple の待ちに上限：netgd-mgr の直し（R221）を他の KOS プログラムと savemgr 本体へ（Opus）

- **背景**：R221 の実機で、答えない VMU を A2 に挿すと netgd-mgr が `main()` の前で止まった（KOS 2.3 の `maple_wait_scan` が無期限、`vbl_autodet_callback` は unit > 0 の無応答で `scan_ready_mask` を立てない）。1ee48b3d は netgd-mgr だけを直し、netgd-menu・netgd-recv・savemgr が同じ待ちを持つことが「残ること」にあった。
- **直したこと**：`tools/netgd-recv/src/ng_maple_wait.h`（ヘッダだけ、`ng_btnguard.h` の隣）に 2 秒で終わる `ng_maple_wait_scan`（netgd-mgr の `mgr_maple_wait_scan` と同じ中身：`thd_poll` で `scan_ready_mask == 0xf` を最大 2000 ms）。`KOS_INIT_FLAGS` のある 1 ファイルで `#define maple_wait_scan ng_maple_wait_scan` → `KOS_INIT_FLAGS(...)` → `#undef`。初期化フラグはどれも変えていない（`INIT_DEFAULT & ~INIT_CDROM` のまま）。
  - 対象：netgd-mgr（自前の関数をこのヘッダに置き換え）、netgd-menu、netgd-t2、netgd-recv、netgd-fwupd、netgd-ogfput、gdprobe、cdvar、g2bench（`g2bench.elf` と `g2netbench.elf`。`main_net.c` は tcpfix 版も同じファイル）。`-I ../netgd-recv/src` の無いもの（fwupd・ogfput・gdprobe・cdvar・g2bench）は相対パスで include。
  - savemgr 本体（vmu-workbench `dc/savemgr/main.c`、ブランチ `feat/maple-wait`、350884d）：`KOS_INIT_FLAGS` を持たず KOS の弱い既定（`init_flags_default.c` の `INIT_DEFAULT`）だったので、`KOS_INIT_FLAGS(INIT_DEFAULT)` を明示して `smgr_maple_wait_scan` を指させた（同じ中身をコピー。別リポジトリなので共有ヘッダは使わない）。netgd-mgr の vendored `third_party/savemgr` は store.c などだけで main.c を含まないので、取り込み直しは要らない。
- **確かめたこと**：DreamSDK のシェルで全部ビルド（警告なし。OpenGDEmu の tools は DreamSDK の KOS と gcc 13.2.0、savemgr は `H:\DC\KallistiOS` と gcc 15.2.0）。10 個の ELF と savemgr.elf のすべてで、`sh-elf-nm` の `_maple_wait_scan_weak` の中身（`objdump -s`）が新しい関数の番地と一致し、KOS の `_maple_wait_scan` はリンクされていない。ホストのテスト：netgd-recv `run_tests.py`（quick）OK、netgd-menu `selftest` OK、netgd-mgr `make -f Makefile.host test` 26 OK（変えたファイルはどれもホスト版に入らない）。
- **残ること**：実機では未確認。答えない VMU は KOS から見えないまま（起動を止めないだけ）。待ちが 2 秒を超えるのは maple の探索が終わらないときだけで、普通の起動は今までどおり。
- 担当：Opus（ブランチ `feat/maple-wait`、ワークツリー `H:\OpenGDEmu-wt-maple`、`build/netgd-b4` の bb72c115 から）。push していない。

### R228 PC 側：GUI と MCP に install-mgr、`send` に Redump の cue/bin（Opus）

- 担当：Opus。ブランチ `feat/pc-install-cue`（worktree `H:\OpenGDEmu-wt-pcfeat`、`build/netgd-b4` の bb72c115 から）。push していない。**実機では何も確かめていない**（疑似 DC `tests/fake_dc.py` だけ）。Sonnet の検証：まだ。
- 問い：(1) `netgd install-mgr`（R221、CLI だけ）を GUI と MCP からも使えるか。(2) ファームが cue/bin を出せる（R222・R226）のに、PC の `send` は `.gdi`／`.cdi` だけ。変換せずに送れるか。
- install-mgr：
  - GUI：「ファイル」メニューと SD の右クリックに「netgd-mgr を SD に入れる...」。CDI を選ぶ（初期値 `launch.find_mgr_cdi()`）→ 番号フォルダ（初期値は最初の空き、02〜9999 の数字だけ）→ ほかの破壊的な操作と同じ確認の窓（目印 `NETGD-MGR.TAG` と A のことを書く）→ 転送の進み具合 → `progress.waiting_approval` で「Dreamcast で A を押してください」の窓 → 完了／「既に netgd-mgr のフォルダ」。DC の `not_mgr` は日本語の文に直す（`adapter.install_mgr`）。
  - MCP：`sd_install_mgr(cdi_path, slot, confirm, expect, wait_s)`。ほかの破壊的なツールと同じ決まり：プレビュー（`expect=["/NN"]`、フォルダの中身、A の注意）→ 同じ引数で `confirm=true` と `expect`。プレビューは (CDI の大きさ・時刻, フォルダ) とフォルダの中身の名前に結び付き、1 回で使い切り。`slot` を省くとプレビューが最初の空き番号を決め（`ops.choose_slot` の「途中のフォルダを再開」に任せるとプレビューと実行の行き先がずれうるため）、確定ではその番号をバックエンドに明示で渡す。PC の CDI は `NETGD_MCP_ROOTS` の中だけ、ガード（`/01`、マウント中）は送る前に断る、netgd-mgr 自身のフォルダ（guard の `self`）は再確認だけ通す。送信と A 待ちは `_op` のジョブ：送っている間は `running`、A の質問が出たら `pending_approval` → `vmu_event_status`。`Backend.sd_install_mgr`（`core_adapter` は `ops.install_mgr`）。
- cue/bin（`netgd/cue.py`、`ops.plan_cue`／`_send_cue`）：
  - 検査はファームの `common/discimg/src/cue.rs` と同じ読み方（`FILE … BINARY`、`AUDIO`／`MODE1/2352`／`MODE1/2048`、`INDEX 00/01`、トラック内の `PREGAP`、`REM HIGH-DENSITY AREA`、大文字小文字・BOM・空行・知らない行）で、ファームが断るものは送る前に断る：ほかのモード・種類、`POSTGAP`、`INDEX 01` なし、ファイルに収まらないトラック、1 ファイルに 2 つのセクタ長、トラックなし、**CD の cue（b4 は r=3）**、11,760 B を超える cue、無い `.bin`。
  - 名前：ファームは `FILE` の名前をイメージのフォルダの中で探す（`b4_card::Sink::find`：8.3、無ければ長い名前、ASCII の大文字小文字は区別しない）。だから `.bin` は**cue に書かれた名前のまま**送り、8.3 にはしない（`.gdi` の道と違い cue を書き換えない）。名前は ASCII の普通のファイル名（フォルダ部分・FAT で使えない字・127 B 超・`name.txt` などの NetGD の名前・`.gdi`/`.cdi`/`.cue`/`.ngp` の拡張子は断る。netgd-mgr の API のパスが ASCII のため）。`.cue` は中身そのままで `disc.cue`。
  - 送り方：netgd-mgr のイメージ・ジョブ（と `netgd-recv` の `manifest.c`）は型 `gdi`／`cdi` しか受けず、記述子を `.GDI`／`.CDI` で確定するので使えない。**普通のファイル**として `PUT /api/sd/file`（範囲ごとの CRC、最後に `X-File-CRC32`）で `.bin` → `name.txt`（→ `NETGD.ART`）→ **`disc.cue` を最後**に送る（全部そろうまでフォルダはファームにとってイメージではない）。`verify`（既定）で送ったファイルを `POST /api/sd/verify` で読み戻して比べる。経路は HTTP だけ（`--via pc` は断る、`auto` は HTTP）。`NETGD.MF` は作らない、連続確保もしない（b4 は断片化を読める、R213）。
  - 再開：同じ大きさ・同じ CRC のファイルは送らない。途中のファイルは `client.write_file(resume=True)` が 1 バイトの範囲（オフセット 1）で DC が持っている位置を聞いて続ける（`offset_mismatch` の `have`、無ければ 0。範囲のデータは本物なので受け付けられても正しい）。`.bin` を送り直すときは先に `disc.cue` を消す。`--slot auto` は、この cue のファイルだけが入っている番号フォルダ（class `other`）を選び直す。`--mode new` は空のフォルダだけ、`overwrite` はフォルダを消してから、`resume` はほかの物があれば `exists`。
  - 題名：`ops.ip_bin_title` が cue の高密度領域の最初のデータトラックの `INDEX 01` のセクタから IP.BIN を読む（netgd-mgr の `mgr_title.c` と同じ）。
  - GUI（ドロップと「イメージを送る」で `.cue`、`.bin` を一緒に選んでもよい）と MCP `sd_send_image`（`.cue` の `FILE` も `NETGD_MCP_ROOTS` の中か確かめる）も同じ道。
- `tools/netgd-send`・`tools/mksdcard` は読んだだけ（変えていない）。
- Sonnet の検証（de856cce、マージ可・直し 6 点）を受けて直した（2 つ目のコミット）：(1) `resume` で、名前が同じで大きさか CRC の違うファイル（`track01.bin` のような名前の別のディスク）を上書きしていた → 何も書かずに `exists`（`detail: different_disc`、`--mode overwrite` を勧める。`name.txt`・`NETGD.ART` だけは置き換える）。名前どおりのファイルはいつも完成品（途中は `~NGTMP.$$$`）なので「DC の書きかけ」の例外は要らない。`--slot auto` は、入っているファイルが**すべて**大きさ・CRC まで同じフォルダだけ（`disc.cue` が同じ文でも `.bin` が違えば選ばない：generic な名前の cue は別のディスクでも同じ文になる）。確かめたファイルは送るときに読み直さない。(2) 再開した PUT が最後に `file_crc_mismatch` なら、そのファイルを 1 回だけ頭から送り直す。(3) MCP `sd_install_mgr` のバックエンドが CDI の横の `name.txt` も `pc_check`。(4) `slot=1` は最初に `protected`（説明つき）で断る。(5) guard の `self` がリスト（と `self_folders`）でも扱う（`netgd.paths.protected_roots` も）。(6) 根の外を指す `.bin` のシンボリックリンクの試験（Windows で作れなければ skip）。ほかに、`sd_send_image` の overwrite のプレビューの鍵に `.bin`／`.gdi` のトラックの時刻・大きさを入れた。
- 試験：`tools/netgd` 274 件（1 件 skip：シンボリックリンクを作れない Windows。最初のコミットで 242 → 269：`tests/test_cue.py` 12、`test_mcp_tools.py` +4（`TestInstallMgr`）と cue の 1 か所、`test_mcp_fake_dc.py` +4、`test_gui_models.py` +4、`test_gui_adapter.py` +2、`test_gui_qt.py` +1。直しで +5：別のディスクの同じ名前、CRC の失敗からの頭からの送り直し、overwrite のプレビューとトラック、シンボリックリンク、install-mgr の `name.txt`。offscreen）、`tools/netgd-send` 111 件、すべて成功。cue は合成の cue と模様のバイトだけ（ゲームのデータは使っていない）。
- 残る危険・未確認：(1) 実機の netgd-mgr で、括弧・空白入りの長い名前の PUT と、オフセット 1 の 1 バイトの範囲の答え（仕様 §PUT では `offset_mismatch {"have"}`、疑似 DC では確認）。(2) netgd-mgr を起動し直すと途中のファイルは頭から（RAM の 1 本だけ）。(3) cue のフォルダは `verify /NN`（`NETGD.MF`）で検査できない。(4) 純正 6.0 は cue を受けない（R222）ので、このフォルダは NetGD のファーム専用。
- 実機で見ること：(a) GUI と MCP の install-mgr で A の窓が出て目印が付く、B で付かない。(b) `netgd send X.cue --slot N` → GDmenu に出て起動（R226 と同じ確認）、途中で止めて同じコマンドで続きから、`ls --titles` に題名。
- **実機（2026-12-05、netgd-mgr 1ee48b3d をフォルダ 176 から単体起動、PC は a645c7e1）**：利用者自身の Redump の cue/bin（空白と括弧入りの長い名前、bin 3 本で 1.1 GiB）を `netgd send <cue> --slot 177` で送信。4%（45 MiB、Track 1・2 は書き終わり、Track 3 の途中）で PC のプロセスを止め、同じコマンドで「途中から再開」→ 検証して確定まで完了（3,304 秒、再開後の送信は約 445 KiB/s）。カードの 177 は bin 3 本・name.txt・disc.cue（最後）。`netgd end` → リセット → GDmenu から 177 を選んでタイトル画面まで（OK）。長い名前の PUT は netgd-mgr で問題なし。Track 3 が先頭から送り直されたか続きからかは、ログが無く確かめていない。

### R229 R227 の maple の待ちを tcpfix 版でもビルドして確かめる（Opus）

- 担当：Opus。ブランチ `feat/leftovers`（worktree `H:\OpenGDEmu-wt-left`、`build/netgd-b4` の 5c326739 から）。push していない。**実機未確認**。
- 問い：R227 は `g2netbench.elf` などをビルドしたが、ネットワークの変種のうち netgd-menu の `make tcpfix`（`netgd-menu-tcpfix.elf`）と g2bench の `make net-tcpfix`（`g2netbench_tcpfix.elf`）は作っていなかった。パッチを当てた `net_tcp.c` と一緒でも `ng_maple_wait_scan` が使われるか。
- やったこと：DreamSDK のシェル（`Invoke-DreamSdkBash`、`make clean` から）で両方をビルド。警告・エラーなし。どちらも「patched net_tcp.c linked, libkallisti.a(net_tcp.o) not pulled」（Makefile の検査）。
- 確かめたこと：`sh-elf-nm` と `sh-elf-objdump -s` で `_maple_wait_scan_weak`（データ）の中身が `_ng_maple_wait_scan` の番地と一致：netgd-menu-tcpfix `0x8c07a828` → `0x8c016338`、g2netbench_tcpfix `0x8c068580` → `0x8c010138`。KOS の `_maple_wait_scan` はリンクされていない。
- 直したこと：なし（ソースの変更は要らなかった）。
- 残ること：実機で、答えない VMU を挿したまま両方の ELF が起動すること（R227 と同じ見方）。

### R230 Redump の cue/bin をイメージ・ジョブの型 `cue` に（R228 の残り (3)、Opus）

- 担当：Opus。ブランチ `feat/leftovers`（R229 と同じ）。push していない。**実機未確認**（ホストの試験と疑似 DC だけ）。
- 問い：R228 は cue の組を普通のファイル（`PUT /api/sd/file`）で送るので、(a) 再起動をまたぐ 8 MiB のチェックポイント（`NETGD.CKP`）が無い、(b) `NETGD.MF` が無く `netgd verify /NN` で検査できない、(c) 連続確保しない。イメージ・ジョブに cue の型を足せるか。
- 決めたこと（マニフェストの型 `cue`）：`.gdi` と同じ作り。`type cue`、`descriptor disc.cue`、`file` の行に `.bin` 全部（**cue に書かれた名前のまま**）・`name.txt`・`NETGD.ART`・`disc.cue`。書いている間 `.cue` は `DISC.NGP`、ベリファイの後の確定（`ngfs_commit_ext`、拡張子 3 B の書き換え）で `DISC.CUE` になる。だから全部そろって確かめるまでファームはフォルダをイメージと見ない（「.cue を最後に置く」の代わり）。ファームは `.cue` をフォルダの中の拡張子で探し（題名の順は `.gdi` → `.cdi` → `.cue`、R222）、`FILE` の名前は 8.3 → 長い名前の順で探す（`b4_card::Sink::find`）ので、名前の書き換えは要らない。
- DC 側（`tools/netgd-recv/src/manifest.c`、netgd-recv・netgd-menu・netgd-mgr が共有）：
  - `ng_manifest_t` の `is_cdi` を `type`（`NG_IMG_GDI`／`CDI`／`CUE`）にし、`ng_manifest_ext()`（"GDI"／"CDI"／"CUE"）を足した。確定（`recv_core.c`、`mgr_image.c`）と `ng_manifest_ngp_name` はこれを使う。
  - cue だけの規則（`cue_names_ok`）：記述子は `.cue` 1 つだけ（ほかの `.gdi`／`.cdi`／`.cue`／`.ngp` は断る：ファームが `.gdi`・`.cdi` を先に取るため）。FAT の短い別名の形の名前（`TRACK0~1.BIN`：`~` があり空白なし、8.3 に収まる）は断る（ファームは 8.3 を先に探すので、長い名前の別のファイルに FatFs が付けた別名と取り違えうる）。記述子が 8.3 であること（`disc.cue`）は今までどおり。
  - `ngfs.c`：`.CUE` を「イメージの拡張子」に（`ngfs_is_image_dir`、`probe` の `has_image_ext`、消すときの記述子を先にする順）。`ngfs_classify` は `.CUE` があれば `complete`（今までは `other`）。
  - netgd-mgr `/api/info` に `image_types: ["gdi","cdi","cue"]`（無ければ古い netgd-mgr：gdi／cdi だけ）。API の番号（`api: 1`）は変えない（項目を足しただけ）。
- PC 側（`tools/netgd/netgd/ops.py`）：`send_image` は DC が `image_types` に `cue` を出していればイメージ・ジョブ（`choose_slot(..., cue_job=True)`：途中のフォルダを `mf_crc` で再開）、無ければ R228 の普通のファイルの道（`_send_cue`）。cue のマニフェストが DC の規則で通らない名前（別名の形など）のときも普通のファイルの道に戻す（ログ `cue_plain`）。ジョブなら `--via pc` も使える（ただし `/pc/` のパスは空白なしだけ。Redump の名前は空白入りなので、普通は `.cue` 以外 HTTP。KOS 版の netgd-mgr は `pc_sources: false` なので実機ではいつも HTTP）。仕様 `docs/design/netgd-manager.md`（`image_types`、型 `cue`）と `bba-sd-write.md`（`type` の行）も直した。戻り値に `kind`。`netgd_send/manifest.py` は型 `cue` と同じ cue の規則（`_validate_cue_names`）。
- 試験：
  - netgd-recv `py -3 test/run_tests.py` 66 件 OK（`selftest` に cue の受け入れ 1・cdi の確定名 1・断る例 +8：知らない型、型と拡張子の食い違い 2、2 つ目の記述子 3、別名の形、8.3 でない `.cue`）。
  - netgd-mgr `make -f Makefile.host CC=gcc test`：unit 449、store 27、fuzz 200,000 回 × 8（辞書に `type cue`）、HTTP 27 件（1 skip：CDI なし）すべて OK。新しい `test_05c_image_cue`：長い名前の `.bin`、途中で止めると `DISC.NGP` だけで `DISC.CUE` は無い・class `partial`、再開して `complete`・`DISC.CUE` の中身・`verify /22`・題名の `kind: cue`、同じ組をもう一度は即 `complete`、別名の形は 422。
  - tools/netgd `py -3 -m unittest discover -s tests -q` 280 件（1 skip）、netgd-send 111 件、OK。`test_cue.py`：R228 の試験は `image_types` の無い疑似 DC（古い netgd-mgr）で残し、`CueJobTest` 6 件（ジョブで送る・`NETGD.MF` と `verify`、確定までは `.cue` が無く `auto` で再開、`complete` の cue フォルダを `auto` が選ばない、別名の形は普通のファイルへ、dcload での `--via pc`、マニフェストの規則）。GUI・MCP の cue の試験は `DISC.CUE` を見るように直した。疑似 DC は `image_types`（None で古い DC）と `.CUE` の class。
  - DreamSDK で netgd-mgr `make cdi`（SD には置いていない）、netgd-menu（普通と tcpfix）、netgd-recv をビルド：警告なし。
- 互換：新しい PC + 古い netgd-mgr → 普通のファイル（R228 のまま）。古い PC + 新しい netgd-mgr → 普通のファイルのまま動くが、cue のフォルダの class が `complete` になるので、古い PC の `--slot auto` は送り終えた cue のフォルダを選び直さず新しい番号に送る（壊しはしない）。R228 で送ったフォルダ（`NETGD.MF` なし）は、番号を指定した `resume` なら普通のファイルの道で続ける（下の (2)）。`--slot auto` のジョブは途中のジョブのフォルダ（`partial` と `mf_crc`）しか選び直さないので、R228 の途中のフォルダは選ばれず新しい番号になる。
- Sonnet の検証（7248ac92、重大なし・危険 4・細かい 2）を受けて直した（2 つ目のコミット）：(1) 普通のファイルの道の `_choose_cue_slot` は、DC が `image_types` に cue を出すとき class `complete` のフォルダも候補にする（送り終えた組を選び直す。古い DC では `complete` は `.gdi`／`.cdi` なので今までどおり `other` だけ）。(2) 番号を指定した `resume` で、フォルダにファイルがあって `NETGD.MF` が無ければ（R228 の送りかけなど）ジョブではなく普通のファイルの道へ（`_legacy_cue_folder`、ログ `cue_plain`。別の物があれば今までどおり `exists`）。(3) 普通のファイルに戻すのは cue の名前の規則の失敗だけ（`netgd_send.manifest.CueNameError`）。ほかのマニフェストの誤り（129 行以上など）は gdi と同じくそのまま上げる。(4) そのときの `--via pc` の断りの文を「この組は普通のファイルで送る」に。(5) netgd-recv の削除の誤りの文に `.CUE`。指摘のうち `ngfs_classify` で迷子の `.cue` 1 つでも `complete` になる点は、class を使うのが GUI の `partial` の判定と表示だけなので変えない。試験 +2（R228 の送りかけのフォルダの続き、ほかのマニフェストの誤りを隠さない）と別名の形の試験に `auto` で 2 回目（選び直して送らない）。tools/netgd 282 件（1 skip）、netgd-send 111、netgd-recv 66、すべて OK。
- 残ること・実機で見ること：(a) 実機の netgd-mgr で cue のジョブ：括弧・空白入りの長い名前の連続確保、確定で `DISC.NGP` → `DISC.CUE`、GDmenu に出て起動（R226 と同じ）。(b) 途中で netgd-mgr を起動し直して同じ `send` でチェックポイントから続く。(c) `netgd verify /NN` が cue のフォルダで通る。(d) netgd-recv（NGTP、PC の netgd-send）は型 `cue` を受けるようになったが、netgd-send の CLI はまだ `.cue` を作らない（使うのは netgd-mgr の道だけ）。

### R231 普通のファイルの PUT を速く：大きいファイルを連続の 1 本に確保してセクタへ直接書く（Opus、実機未確認）

- 担当：Opus（実装）、Sonnet（検証）。ブランチ `feat/put-speed`（worktree `H:\OpenGDEmu-wt-putspeed`、`build/netgd-b4` の 18e933d0 から）。push・マージしていない。**実機未確認**（ホストの試験と DreamSDK のビルドだけ）。
- 問い：R228 の実機で 1.1 GiB の `.bin` の `PUT /api/sd/file` が約 445 KiB/s。イメージ・ジョブ（約 635 KiB/s と聞いていた）より遅いのはなぜか、速くできるか。
- 先に分かったこと：635 KiB/s の出どころは R219 の**普通のファイルの PUT 2 MiB**（3.2 s）で、イメージ・ジョブの値ではない。比べているのは「小さい PUT」と「大きい PUT」で、どちらも FatFs の道。PC 側は 2 つの道で同じ（16 KiB の範囲を 1 つずつ、答えを待ってから次。`CHUNK`/`PUT_RANGE` 16 KiB、KOS の受信窓 20 KiB のため。R178）。範囲ごとの CRC（X-CRC32 の照合 + 全体の CRC）はどちらも 2 回。
- ホストで数えた（`/api/test/sim` に書き・読みのコマンド数を足した。16 KiB の範囲、1 MiB あたり）：
  - 旧 PUT（FIL）：クラスタ 16 KiB で書き 67.1 回（データ 64 + FAT 約 3）・1 セクタの読み 3.4 回（FAT、2 回読み）。クラスタ 4 KiB では書き **268 回**（FatFs はクラスタごとに書きを分け、隣り合っても 1 本にしない）・読み 12.9 回。FAT は 1 本目と 2 本目の両方に書き、128 クラスタの境目では窓が行き来する（N→N+1→N→N+1 で 3 回ずつ）。FAT の鎖の頭からの辿り直しは無い（`f_tell == have` なので `f_lseek` しない）。
  - イメージ・ジョブ：データ中は 64.1 回（範囲 1 つ＝1 コマンド）、FAT・ディレクトリの書きは 0（最初に連続確保 `ngfs_alloc_file` + `f_expand`、データは `ngblk_write` で直接）。
  - 推定：実機の差は、データの書きの合間に入る FAT の 1 セクタ書き（別の場所へのランダムな小さい書き。SD カードは連続の書きの合間のランダム書きが遅い）と、大きいファイルでカードの持続の速さに落ちること。小さい 2 MiB ではそれが見えない。**実機で測っていない推定**。
- 変えたこと（`tools/netgd-mgr/src/mgr_sd.c`）：
  - `size` が 1 MiB 以上の PUT は、`offset=0` で `~NGTMP.$$$` を `size` の**連続した 1 本**に確保（`ngfs_alloc_file`、`ngfs_wfile_open` の FAT の確認で `base_lba`）し、データは RAM の 128 KiB（`up_buf`）にためて 256 セクタの `ngblk_write` で書く。途中で FAT・ディレクトリを書かない。最後の範囲で X-File-CRC32 を確かめ、残り（最後の半端なセクタは 0 で埋める）を書いてから名前変更。プロトコルは同じ（`have` は RAM にためた分も数える、`offset_mismatch`・`file_crc_mismatch`・201/200 も同じ）。電源断のときは今までどおり名前は変わらない（残る `~NGTMP.$$$` は全体の大きさ、次のアップロードで消える）。
  - 確保は最初の範囲の要求の中なので、古い PC（30 s、時間切れなら offset 0 から送り直す）のために上限：FAT の 128 セクタ分（32 KiB クラスタで 512 MiB）まで、空きの探索は 1,024 セクタまで（`ngfs_find_budget`、`netgd-recv/src/ngfs.c` の `find_run`。超えたら「連続の領域なし」）。PC が `contig=1`（「待てる」）を付ければ 2,048 セクタ分まで・探索は無制限（表が古ければ FAT 全体を読み直す。イメージ・ジョブと同じ）。小さいファイル・連続の領域が無いとき・FAT の確認が通らないときは今までの FIL の道（ログ `put: ... FIL path`）。
  - 範囲の CRC：照合済みの X-CRC32 を `ng_crc32_combine`（`netgd-recv/src/crc32.c`、zlib の crc32_combine、同じ長さが 2 回続いたら 32 列の演算子を作って以後は 32 段の積）で全体の CRC に足し、2 回目の CRC の計算をやめた（PUT と、チェックポイントで分かれないイメージの範囲）。SH4 で 16 KiB あたり約 0.8 ms と見込む。
  - イメージ・ジョブがフォルダを空にする前に、そのフォルダへの普通のアップロードを捨てる（`mgr_sd_drop_in`。直接書きは消されたクラスタにも書いてしまうため。旧 FIL の道でもクラスタ 1 つ分は同じ危険があった）。
  - PC（`tools/netgd/netgd/client.py`）：1 MiB 以上のファイルの最初の範囲に `contig=1` と待ち時間 180 s（`IMAGE_BEGIN_TIMEOUT`）。古い netgd-mgr は `contig` を無視する。
  - 仕様 `docs/design/netgd-manager.md` §PUT に追記。
- 変えた後のホストの数え（1 MiB あたり、16 KiB の範囲）：書き **8 回**（256 セクタ）、データ中の FAT の書き・読み 0（クラスタ 16 KiB：64 MiB で 4,294 → 582 回、うち確保 70。クラスタ 4 KiB：32 MiB で 8,582 → 390 回）。確保の費用は FAT のセクタ 1 つにつき 1 セクタのコマンド約 9 回（32 KiB クラスタの 1.1 GiB で FAT 282 セクタ → 約 2,500 回、最初の範囲だけ）。
- 期待：データの書きのコマンドが 1/8、データ中のランダムな FAT の書きが 0 になるので、大きいファイルでも少なくとも小さい PUT の約 635 KiB/s、カードの書きが律速ならそれ以上（R217 の 256 セクタの書きはカードだけで 1,731 KiB/s）。上限は PC と DC の 1 往復ずつのやりとり（16 KiB の窓）。重ねて送る（パイプライン）のは KOS の受信窓を広げる必要があり、今回はしない。**数字は推定**。
- Sonnet の検証（afb2fde2）：データを壊す道は見つからず（削除・名前変更・新しい offset 0・イメージ・ジョブ・セッションの終わり・再マウントはどれも先にアップロードを捨てる。バッファとセクタの計算、半端な範囲、1 MiB の範囲も確認）。指摘 3 点を直した（ae32e05e）：(1) 古い PC の 30 s で最初の範囲の確保が間に合わない恐れ → `contig=1` で分けた上限、(2) 長さが変わるたびに 32 列を作るのは遅い → 新しい長さは直接ずらす、(3) 表が古くなると探索の上限で FIL の道に戻る → `contig=1` なら無制限に読み直す、戻るときはログ。
- 試験：netgd-mgr `make -f Makefile.host CC=gcc test`：unit 473（+24 `t_crc_combine`）、store 27、fuzz 200,000 × 8、HTTP 29 件 OK（CDI を作ったので skip なし。新しい `test_03b_upload_large_direct`：3 MiB + 777 B を 512 の倍数でない範囲で、途中の `have`、全体の CRC の誤りで捨てる、読み戻し・verify、2 MiB でデータ中は 128 KiB のコマンドだけ、小さいファイルは FIL、17 MiB は `contig=1` の有無で道が変わる。`test_03c_image_job_drops_upload_in_its_folder`）。netgd-recv `py -3 test/run_tests.py` 66 件 OK。tools/netgd 283 件（1 skip、+1 最初の範囲の `contig` と待ち時間）OK。DreamSDK で `build.ps1 -Cdi`（netgd-mgr.elf・netgd-mgr.cdi、警告なし。SD には置いていない）。ゲームのデータは使っていない（模様のバイトだけ）。
- 実機で測ること：
  1. 新しい netgd-mgr（このブランチの `make cdi`）を単体起動し、新しい PC で 1 GiB 前後のファイルを普通の PUT で送る：`Measure-Command { py -3 -m netgd put <1GiB のファイル> /178/speed.bin --overwrite }`（R230 以降の `send X.cue` はイメージ・ジョブを使うので PUT の測りにならない）。旧 netgd-mgr（1ee48b3d）でも同じファイルで測り、KiB/s を比べる。最初の範囲の時間（確保）は netgd-mgr の画面・ログ（`put: ... FIL path` が出ないこと）で見る。
  2. 2 MiB の PUT も測り、小さいファイル（FIL の道、変わらないはず）と大きいファイルの差が消えたか。
  3. 古い PC（`contig` なし）で 600 MiB（上限 512 MiB を超える → FIL の道）と 400 MiB（連続の道）を送り、最初の範囲が 30 s の内に答えること。
  4. 送ったファイルを `netgd verify`（または PC で読み戻し）でバイト一致、カードを PC で chkdsk。

### R232 PC の GUI とコマンドを exe に（PyInstaller、Opus）

- 担当：Opus。ブランチ `feat/gui-exe`（worktree `H:\OpenGDEmu-wt-exe`、`build/netgd-b4` の 18e933d0 から）。push していない。**実機では何も確かめていない**（疑似 DC だけ）。
- 問い：Python の無い PC でも NetGD マネージャー（PySide6 の GUI、R228 まで）と `netgd` コマンドを使えるようにできるか。今までの `packaging/` は GUI だけを `packaging\dist\netgd\netgd.exe` に作っていた（約 160 MB）。
- やったこと：
  - `packaging\netgd.spec` を作り直し：`Analysis` を 2 つ（GUI と CLI）、`COLLECT` 1 つで **1 フォルダ** `tools\netgd\dist\netgd\` に `netgd-gui.exe`（コンソールなし）と `netgd.exe`（コンソール、Qt なし）。`_internal\` を共有。exe に Windows の版情報（`netgd.__version__` から）。入口は `netgd_gui_entry.py`・`netgd_cli_entry.py`。
  - 1 ファイル形式にしない：起動のたびに Qt を `%TEMP%` に展開する（数秒、ウイルス対策ソフトも毎回）うえ、2 つの exe がそれぞれ Python と Qt を抱える。
  - 大きさ：PySide6 は QtCore／QtGui／QtWidgets 以外のモジュールを全部外し、opengl32sw・Qt6OpenGL・Direct2D の platform プラグイン・PDF・QML・Qt の翻訳・ICO 以外の画像形式を落とす。ssl／_hashlib（HTTP だけなので libcrypto・libssl が要らない）、numpy（Pillow が引き込んでいた）、unittest など。最初の 109 MB → **61.4 MB**（exe はそれぞれ 2.6〜2.7 MB）。Pillow は残す（入っていれば NETGD.ART を JPG などから作れる）。
  - `packaging\build_exe.ps1`（PowerShell 5.1）：出力を `tools\netgd\dist\`・作業を `tools\netgd\build\` に変え、最後に `netgd.exe --version` と `netgd-gui.exe --selftest`（offscreen）で起動を確かめる（`-NoSmoke` で省く）。`tools\netgd\.gitignore` に `dist/`・`build/`。
  - exe で動くように：`launch.exe_dir()`（PyInstaller のときだけ exe のフォルダ）。exe の隣の `netgd-mgr.cdi`・`netgd-mgr.elf`・`dc-tool-ip.exe` を探す（環境変数の次、DreamSDK・`PATH` の前）。`ping` は `CREATE_NO_WINDOW`（窓の GUI から黒い窓が一瞬出ないように）。exe からは `.py` の dc-tool は起動できないので `no_dc_tool` で止める。GUI は `--version`、`--selftest`（疑似 DC で窓を開き 1.5 秒で閉じて 0、エラーの箱は数えて 1、ほかの箱で止まったら 10 秒後に 3）、窓だけの exe では `sys.stdout`／`stderr` が None なので null デバイスへ。題名に版（`NetGD マネージャー 0.1.0`）。
- 確かめたこと（2026-12-05、PySide6 6.12.1・PyInstaller 6.22.3・Python 3.12.10）：`netgd.exe --help`、`netgd.exe --host 127.0.0.1 --port 9 --retries 0 info` は日本語の「つながりません」で終了 1（スクリプト版と同じ）。`tests\fake_dc.py 18089` に `netgd.exe` で `info`・`ls /`・`mkdir /EXETEST`・`put`・`ls /EXETEST`・`vmu ls`・`df`・`end` が通った。`netgd-gui.exe --selftest` は Windows の画面（qwindows）と offscreen（日本語・英語）で 0、知らない引数は 2。PE のサブシステムは GUI 2・CLI 3。tools/netgd の試験 288 件（1 skip、+6 `tests/test_packaging.py`：exe の隣の探し方、環境変数が先、`.py` の dc-tool を断る、`--version`、null の stdio）。
- Sonnet の検証：バグなし。直したこと：`.py` の dc-tool の断りを `no_elf` とログのフォルダ作りより前に、`--selftest` に止まったときの見張り、`build_exe.ps1` の `QT_QPA_PLATFORM` を try/finally で元に戻す。
- 入れていないもの：MCP サーバ（`netgd.mcp_server`）は exe に入れていない（MCP SDK が要る。今までどおり `py -3`）。
- 残ること：(a) Python の入っていない別の PC で `netgd-gui.exe` を起動（VC ランタイムは `_internal\` に入っている）。(b) 実機で exe から `start`（dc-tool-ip を exe の隣に置く）と `install-mgr`（`netgd-mgr.cdi` を隣に置く）。(c) ウイルス対策ソフトの誤検知（署名なし）。

### R233 実機試験の前のバグ探し：R231 の大きい PUT・R230 の cue・R232 の exe（Opus、Sonnet 検証）

- 担当：Opus（調べと直し）、Sonnet（検証）。ブランチ `fix/pre-hw`（worktree `H:\OpenGDEmu-wt-debug`、`build/netgd-b4` の cb9584eb から）。push・マージしていない。**実機未確認**（ホストの試験と DreamSDK のビルドだけ）。
- 問い：実機試験の前に、R231（大きい PUT を連続の 1 本に確保してセクタへ直接書く）・R230（cue のイメージ・ジョブ）・R232（exe）に、SD カードを壊すバグが無いか。
- 作った試験の道具：
  - ホストの `/api/test/sim?cut_after=N`（あと N セクタ書いたら電源断：以後カードの I/O はすべて失敗、試験はサーバを殺す＝FatFs の RAM の中身は消える）と `dead`。
  - `tools/netgd-recv/test/fatcheck.py` に FSInfo の空き数・空きクラスタ数。netgd-mgr の HTTP 試験は**毎試験の後**にカードを fatcheck（構造の誤り・FAT 1 と 2 の違い・迷子のクラスタ 0）。
  - 新しい `tools/netgd-mgr/test/test_powercut.py`（`make -f Makefile.host powercut`、約 40 分、`NETGD_SWEEP=full` で全部の書き）：PUT の連続の道（上書き 512 B クラスタ・新規 4 KiB クラスタ・24 個のファイルで混んだフォルダ）、FIL の道（上書き）、cue のイメージ・ジョブを、確保・最後の範囲から終わりまでは書き 1 つごと、データ中は約 12 か所で電源断 → fatcheck（構造・迷子は FatFs 自身が残す所だけ＝確保中と削除中、連続の道のデータ中は 0）・最後の名前は「無い／古いファイル全部／新しいファイル全部」のどれか・見えるイメージ（`.CUE`）は全部そろっている → 新しいサーバで同じ転送を終え、もう一度検査。ほかに、PC のクライアント（tools/netgd）で送っている途中に netgd-mgr を起動し直す試験（RAM の分は消え、`have` 0 → クライアントは最初から送り直し、結果は完全で迷子なし）と、端の大きさ（1 MiB−1 は FIL、1 MiB・1 MiB+1・128 KiB とクラスタの倍数と半端、セクタの途中で終わるファイル、512 の倍数でない範囲と短い最後の範囲。クラスタ 512 B／1 KiB／4 KiB／16 KiB）、ほぼ満杯で空きが細切れのカード（FIL の道に戻る、満杯は 507、4 GiB 以上は 400）。
  - `test_fuzz.c` に PUT のモデル・ファズ `f_put`（25 回に 1 回）：カードの上で、範囲・続かない範囲・X-CRC32 の誤り・新しいアップロード・tmp の DELETE・フォルダの削除と名前変更・フォルダを空にするイメージ・ジョブ・セッションの終わりを混ぜ、答えをモデル（`have`・`offset_mismatch`・`complete`）と比べ、終わったファイルを読み戻し、400 歩ごとにセッションを終えて fatcheck（`NETGD_FUZZ_PY`、Makefile が渡す）。
  - `test_unit.c` に `ng_crc32_combine` の性質試験（ランダムな分け方 3000 回、同じ長さの繰り返しと別の長さの混ぜ、4 GiB−1 の 0 のずらし）。
  - netgd-recv `run_tests.py` に `TestCueSweep`（cue のジョブを sdw の電源断スイープに。`/pc/` は空白不可なので括弧入りで空白なしの名前。`fatcheck.visible_images` は `.cue` も数える）。
- 見つけて直したバグ：
  1. **（中）上書きの PUT の電源断で、最後の名前に空のファイルが残る**（`mgr_sd.c` `sd_unlink_file`、R231 より前から）。古いファイルを消すのに `ngfs_alloc_file(path, 0)`（まず 0 に切り詰めて同期）→ `f_unlink` だったので、その間で切れると古いファイルの名前に 0 バイトのファイルが見える。スイープの cut 3128/3170 で見つけた。直し：`ngfs_unlink`（`ngfs.c`：`note_overwrite` で空きの表に知らせてから `f_unlink`。FatFs の `f_unlink` はエントリを先に消して鎖を後で放すので、切れても迷子のクラスタが残るだけ）。削除・名前変更の上書き・tmp の片付けも同じ関数。
  2. **（中）FIL の道のアップロードを tmp を残して捨てると、その鎖が全部迷子になる**（`mgr_sd_drop(0)` が `f_close` しない。FatFs は tmp のエントリの大きさと先頭クラスタを `f_sync` で初めて書く）。tmp の DELETE、フォルダを空にするイメージ・ジョブ（R231 の `mgr_sd_drop_in`）、再マウントで起きる。試験 `test_03d` で 48 クラスタの迷子を再現（直す前）。直し：`mgr_sd_drop` は 1＝閉じて消す、0＝閉じて残す、−1＝I/O なし（セッションの喪失・ARMED でない終わり）。Sonnet の指摘で再マウントのときは 1（もう誰も続けられない tmp を消す。連続の道なら最大 4 GiB の確保が残っていた）。
  3. **（小）`offset_mismatch` の `have` が、同じ名前で大きさの違うアップロードの値を返す**。ファイルを変えて同じ名前で送り直すと、PC の再開がその `have` から始めて断られ続け、再試行が尽きて失敗した。直し：名前と大きさが両方同じときだけ `have`。
- 調べてバグが無かったこと：直接書きと FatFs のキャッシュ（直接書くのは tmp に確保済みのクラスタだけ、確保の後 `f_sync`→`f_close` してから書く、窓に乗るのは FAT とディレクトリだけ）、DELETE・名前変更・イメージ・ジョブ・セッションの終わり・再マウントはどれも先にアップロードを捨てる（パスは印字可能な ASCII だけ・8.3 の別名での変更は断るので、名前の比べ方の抜けは無い）、バッファとセクタの計算、`ngfs_find_budget`、`ng_crc32_combine`（全部 `g_sd` の中）。R230：再起動をまたぐ cue の再開、電源断で見えるのは完全な組だけ、空白と括弧の名前、verify。R232：`tests/test_packaging.py` を含め tools/netgd 289 件 OK、`py -3 -m netgd --version`/`--help` は普通に動く。
- 試験（2026-12-05）：netgd-mgr `make -f Makefile.host CC=gcc test`：unit 476、store 27、fuzz 200,000 × 8 + PUT 8,000 歩、HTTP 30 件（CDI を作ったので skip なし）。fuzz 2,000,000 × 8 + PUT 80,000 歩（読み戻し 3,245・カード検査 198）OK。`test_powercut.py`：direct-ow 113 回の断（cut の後：古い 72・無い 40・新しい 1）、direct-4k 282、direct-crowd 85、fil-ow 90、cue 79（見える 5）、再起動 1、端の大きさ 2（full でクラスタ 4 種）すべて OK。netgd-recv `py -3 test/run_tests.py` 67 件 OK（+1 cue スイープ 79 回の断）。tools/netgd 289 件（1 skip）OK。DreamSDK で `build.ps1 -Cdi`（netgd-mgr.elf・.cdi、警告なし。SD には置いていない）。
- 残ること・実機で見ること：
  (a) 名前変更の窓：FatFs の `f_rename` は新しいエントリを書いてから古いエントリを消す。2 つが別のセクタにあり、その間で電源が切れると `~NGTMP.$$$` と最後の名前が同じ鎖を指す（交差）。次のアップロードがその `~NGTMP.$$$` を消すと、最後のファイルのクラスタが放される。R231 より前からある FatFs の性質で、スイープ（混んだフォルダを含む）では起きなかったが、無いとは言えない。イメージ・ジョブの確定は 1 セクタの拡張子の書き換えなので当たらない。
  (b) 上書きの PUT は「古いファイルを消す → tmp の名前を変える」なので、その間で切れると最後の名前は無い（古いファイルも無い）。空のファイルよりは良い。
  (c) FIL の道（1 MiB 未満・連続の領域が無いとき）は、データ中の電源断でそのファイルの鎖が迷子になる（エントリは最後の `f_sync` まで書かれない、前から）。連続の道はデータ中の断で迷子 0。
  (d) ホストのカードは Windows の `fseek(long)` のため 2 GiB まで：32 KiB クラスタのカードは試せていない（コードはクラスタの大きさに依らない作り）。実機のカード（たぶん 32 KiB）で R231 の 1〜4 を見ること。
  (e) R231 の実機の項目（速さ、最初の範囲の時間、古い PC の 30 s、`netgd verify`、PC で chkdsk）はそのまま。chkdsk で迷子・交差が出ないことを見る。

### R234 まとめての実機試験の準備：キットを作るスクリプト・PC 側の手順のスクリプト・手順書（Opus）

- 担当：Opus。ブランチ `feat/hwprep`（worktree `H:\OpenGDEmu-wt-hwprep`、`build/netgd-b4` の cb9584eb から）。push・マージしていない。**実機は使っていない**（BBA・dc-tool-ip・probe・SD カードには触れていない）。
- 問い：実機の確認待ち（R227 maple の上限、R229、R230 cue のイメージ・ジョブ、R231 大きい PUT、R232 exe、判断メモ read-mode-default.md §7 の H1〜H5・H8、VMU の試験）を 1 回の座り作業で、リセットとファームの入れ替えを少なく片づけられるか。
- 作ったもの：
  - `tools/netgd/hwtest/build-hwkit.ps1`：`H:\netgd-test\hwkit\`（リポジトリの外。中にあれば断る）に、新しい netgd-mgr の CDI／ELF、netgd-menu.elf（dcload 用）、製品の設定の v7n の OGF（`b4,resident`、`NETGD_B4_DIR=01 NETGD_B4_NOP=auto NETGD_B8_RD=v7n`、ほかの `NETGD_*` は消して既定、`DEFMT_RTT_BUFFER_SIZE=4096`、タグ `b8i7n`、fwimage `--layout 16k seal` → `build --format 3`（大きさの確認）→ `--fill`）、任意の H8 の試験ビルド、戻し用の OGF の写し（b8i-v7n・b8i-v6・b7v14）、OGF ごとの netgd-ogfput（`OGF_PATH=/pc/netgd-test/hwkit/fw/…`）、exe（`build_exe.ps1`、隣に netgd-mgr.cdi／.elf）、乱数の試験ファイル（1 GiB と 2 MiB、種つき、同じなら作り直さない）、`MANIFEST.txt`（commit・大きさ・sha256・CRC32）。何度でも走らせられる（マージの後に本流で作り直す）。
  - `tools/netgd/hwtest/hw-session.ps1`（PowerShell 5.1）：区切り A0（旧 netgd-mgr 176 で info・カードの一覧・`NETGD.OGF` のハッシュ）→ A1（旧の PUT）→ A2（178 に install-mgr、A2 に VMU を挿して起動）→ A3（新の PUT）→ A4（`verify --crc32`、`-ReadBack` で GET）→ A5（古い PC のふり：`contig` なし・30 s で 400／600 MiB の最初の範囲だけ）→ A9（`/NGHWTEST` を消す）→ D（exe・GUI）→ E（`vmu-write-test.ps1`）→ A6（cue を 179 へ、150 s で止め、netgd-mgr を起動し直して `--json` の `resumed: true`、`verify /179`、GDmenu から起動）→ C（netgd-menu を dcload から、A2 に VMU）→ B（ハッシュが v7n なら何もしない、違えば `-AllowFlash` のときだけ netgd-ogfput）→ H（H1〜H5 を問いで記録）→ H8（任意）、R（戻す）。`-Section`／`-From` で続きから。書くのは自分で作るフォルダ（178・179・`/NGHWTEST`）だけで、A0 の時点であったフォルダと `01 150 0151 0152 160〜163 170 172〜177` は断る。消すのは `/NGHWTEST` だけ。記録は `H:\netgd-test\hw-session-<日時>.txt` と `hwkit\session\results.txt`。
  - `tools/netgd/hwtest/hwkit_util.py`：試験ファイルの生成、sha256／CRC32、カードの一覧（読むだけ：種類・題名・高密度域の音声トラック＝ CD-DA の候補・高密度域の 2352 B のデータトラック＝ MvC2 の形）、古い PC の最初の範囲。
  - `docs/research/hw-session-2026-12.md`：ユーザー向けの順番つきの手順書（区切りごとの操作・期待する画面・合否・時間・戻し方・開いている問い）。
- 分かったこと：
  - **H1〜H5 にファームの入れ替えは要らない見込み**：R226 で入れた b8i-v7n（製品の設定）がそのまま判断メモ §7 の対象で、R225（44704c93）から cb9584eb までファームのコードは `pinfind.rs` の 1 行（b4 に入らない）しか変わっていない。A0 でカードの `NETGD.OGF` のハッシュを比べて決める。
  - 作り直した v7n はイメージ **113,152 B**（上限 114,176 B、**残り 1,024 B**）、b8i-v7n と同じ大きさ。バイトは違う（51,206 B）：panic の場所に埋まるソースの絶対パス（worktree の名前）の違いで、後ろの配置がずれるだけ。パスの長さで大きさが変わりうるので、512 B の境目の近くでは注意（今は残り 1,024 B）。H8 の試験ビルド（`NETGD_B7_SDERR_N=50 NETGD_B8_RD=v7n NETGD_B4_DIAG=1 NETGD_B4_SDW=0`）は 108,032 B。
  - netgd-mgr は `NETGD.OGF` に書けない（R219 の保護）ので、「SD の自動更新を netgd-mgr で置いて」はできない。ファームは netgd-ogfput（dcload）か、PC で SD に置くかだけ。
  - 以前の計画の「フォルダ 150 = Crazy Taxi」は誤り：150 は gd_b0hello の細切れ（R213）、0151 が細切れの Crazy Taxi。普通の Crazy Taxi・MvC2・CD-DA のゲームの番号は A0 の一覧で決める（b7 の計画では 16・17）。
  - netgd-menu は dcload から走らせられる（一覧と起動だけ、README）ので、フォルダ 01 を入れ替えずに C ができる。
- 試験：キットのビルドを 1 回通した（261 s、`H:\netgd-test\hwkit\MANIFEST.txt`、commit cb9584eb）。`hw-session.ps1` を疑似 DC（`tests/fake_dc.py`、標準入力で答え）に向けて A0・A1・A2・A3・A4・A5・A6（合成の cue/bin、8 s で止めて続き、`verify /179`）・A9・B を通し、フォルダの守り（176・0151 を断る、150 が既にあれば止まる）を確かめた。D（GUI が開く）・C・H・H8・R は実機の手順だけ。
- 残ること：実機で手順書のとおりに行う（ユーザー）。fix/pre-hw の直しのマージの後、本流で `build-hwkit.ps1` を走らせ直す。B で書くとき・H8・R は書き込み前のレビュー（Sonnet）の後で `-AllowFlash`。

### R235 まとめての実機試験（2026-12-05 夜、hw-session の手順、ファームは b8i-v7n のまま）

- **A0**：旧 netgd-mgr（176）でカードの一覧とファームの確認。カードの `NETGD.OGF` = b8i-v7n（sha256 b2276f84…、判断メモ §7 の製品の設定）→ v7n の確認はファームを入れ替えずに実施。
- **A1/A3 PUT の速さ**（合成データ、同じカード）：旧 2 MiB 422 KiB/s・512 MiB 496 KiB/s（1,056 s）→ 新（R231/R233、フォルダ 178）2 MiB 442 KiB/s・512 MiB **534 KiB/s**（982 s、+8%）。カードへの書き込みは減ったが、律速は 16 KiB ずつ返事を待つやり取り（R231 の予想どおり、パイプライン化は KOS の受信窓を広げないとできない）。
- **A4**：4 ファイルとも DC 側の `verify --crc32` OK（512 MiB は 234 s）。**A5**：古い PC の最初の 1 区間は 400 MiB で 1.13 s、600 MiB で 0.73 s（30 s の制限に十分）。**A9**：/NGHWTEST を削除。
- **A2**：`install-mgr --slot 178`（1 回目は A が 60 s に間に合わず時間切れ、2 回目に A で TAG）。新 netgd-mgr は cue のイメージ・ジョブに対応（`image_types` に cue）。ARM すると `self_folders ["/176","/178"]`（ARM 前の info では空：ARM のたびに探す仕様どおり）。今回 A2 の VMU は普通に答えた（以前の無応答は再現せず）ので、2 s の打ち切りそのものは試せていない。
- **A6 cue のイメージ・ジョブ（R230）**：Crazy Taxi の cue/bin を 179 へ、2%（22.7 MiB）で PC を止め、Dreamcast をリセットして netgd-mgr を起動し直してから `--mode resume` → 19 MiB 付近（8 MiB の区切り）から再開、2,532 s で確定、`verify /179` 全ファイル OK、GDmenu から起動してタイトルまで（OK）。コミット後の名前は `DISC.CUE`（大文字。ファームは大小を区別しない）。
- **D exe（R232）**：`netgd.exe` で info・ls・vmu ls、`netgd-gui.exe` で接続・一覧・VMU の表示（OK）。
- **H1〜H5（v7n、判断メモ §7）**：H1 Crazy Taxi（フォルダ 16）A からタイトルまで 14 s・プレイで止まりなし、H2 MvC2 対戦 OK、H3 CDDA TEST 音の途切れなし、H4 0151・174・177 すべてタイトルまで、H5 ゲーム中のリセット 3 回 OK・基板のボタンで次のディスク → ゲームがリセットして `reset_goto = 1` で GDmenu（今までどおり）。**全部合格 → 判断メモ §8 により既定を v7n にしてよい。**
- **C netgd-menu（R227）を dcload から**：一覧の前の画面まで止まらずに出た（A2 に VMU）。ただし「The drive did not answer 52 00」：dcload から起動すると G1 の保護が残る（netgd-mgr は e9eaaac8 で起動時に外している、netgd-menu には無い）。R227 とは別の既存の制限。
- **E（VMU 書き込み）**：捨ててよい VMU が無いので省略。H8・H7：プローブ無しで省略。
- 残り：netgd-menu に G1 の保護を外す処理（dcload 起動時）、既定を v7n に、PUT のパイプライン化（KOS の受信窓）、試験後のカードの chkdsk（未実施）。

### R236 読みの既定を v7n に、netgd-menu の G1 の保護（Opus、Sonnet 検証）

- **既定を v7n に**（判断メモ §8 の 2、R235 の H1〜H5 合格を受けて、ユーザーの了承）：`common/psload/src/b7.rs` に `Rd::DEFAULT = V7n`、未指定・空は v7n、`v6` は明示。`mcu/netgd/src/b4_srv.rs` の `RD`：未指定で `NETGD_B7_RD=v4` のときだけ v6（v4 は先読みと併用できない）。テスト（psload 34 組）更新。
- ビルド：b4・b4+resident・v4（未指定 → v6）OK。製品の設定（`NETGD_B4_DIR=01 NETGD_B4_NOP=auto`、b4+resident）text+data 113,072 B（上限 114,176）。`NETGD_B4_DIAG=1 NETGD_B4_SDW=0` は v7n・v6 とも入る。DIAG+SDW は v6 でも入らない（もとからの制限、R218）。
- **netgd-menu**：`main()` の先頭（画面・BIOS フォントより前、ほかのスレッドが無いうち）で `fw_bus_enable()`。dcload から起動したとき「The drive did not answer 52 00」（R235）だったのは G1 の保護が残っていたため（netgd-mgr は e9eaaac8 で同じ処理）。保護がもう外れていれば何もしない（GDmenu のフォルダ 01 から起動したとき）。ELF に `_fw_bus_enable` を確認。実機未確認。
- Sonnet の検証：問題なし。指摘（任意）：保護を外しても 3 にならなかったときの表示、古い文書の「既定 v6」→ 追記で対応（`read-mode-default.md`・`read-speed-r223.md`）。
- **実機（2026-12-05 深夜、dcload から kit の netgd-menu.elf、ファーム b8i-v7n）**：「did not answer 52 00」は出なくなり、「Looking for the NetGD firmware ...」で止まった（30 s 以上）。dcload の出力は 2 回目の `vid_set_mode` まで＝ `fw_bus_enable` は戻っている。コードから：52 00 と E0 03 の問い合わせには時間の上限がある（`fw_probe_netgd`）ので、止まったのはその先の `ngdev_init` → KOS `g1_ata_init`（device 1 = SD のセカンダリ）と見る。b4 の製品ファームは device 1 を鍵つきの E0 ARM（SDW）のあとにしか出さない（netgd-mgr・netgd-recv は ARM してから使う）が、netgd-menu は ARM しない（b0 世代の前提のまま）。**G1 の保護の修正は効いた。netgd-menu は製品ファーム（b4）では SD を読めない（既存の制限、未対応）**。直すなら netgd-menu に読みだけの ARM を入れる。

### R237 netgd-menu を製品ファーム b4 で動かす：読みだけの SDW ARM、デバイス 1 の待ちに上限（Opus、Sonnet レビュー）

- 担当：Opus（実装・ホスト試験・ビルド）、Sonnet（レビュー）。ブランチ feat/menu-arm（build/netgd-b4 c1f04b44 から、push しない）。実機・BBA には触れていない。
- 問い：R236 の実機で netgd-menu が「Looking for the NetGD firmware ...」で止まる。原因は `ngdev_init` → KOS `g1_ata_init` の IDENTIFY：b4 は ARM していないデバイス 1 のコマンドに答えず（`b4_sdw.rs` `dev1`、BSY のまま）、g1ata の `g1_ata_wait_nbsy` には上限が無い。
- プロトコルの確認（`b4_sdw.rs`・`b4_srv.rs`）：ARM `E0 10 "NGSW" t_lo t_hi`（t 秒無通信で終わる、0 = 120 s。E0 10..13 とデバイス 1 のコマンドが通信に数える）、DISARM `E0 11 "NGSW"`（ARM していなければ何もしない）、INFO `E0 13`（48 B、flags bit0 armed、end 1 DISARM / 2 timeout / 3 reset / 4 stop）。ARM の間は `52 82`／`52 81`（ディスク切替）と CD-DA の再生を断る（CHECK 5/24/00）、ボタンの切替も止める。DC リセットで終わる。b4 は名前でのマウント（E0 02/05）を持たない。読むだけならファームのカードの見方は変わらないのでリセットは要らない（reset_required は書き込みのときだけ）。前に残ったデバイス 1 のコマンドは次の ARM が ABRT で終わらせる。
- 結論（設計）：
  - 新しい `tools/netgd-menu/src/nm_sd.c`：VERSION の caps に `FW_CAP_SDW` があれば ARM 方式、無ければ従来どおり（デバイス 1 は常にある）。**ARM**：最初のカード読みの前（`boot_work`）と、一覧に戻るとき（失敗した起動のダイアログの後、ネットワーク画面の後：`sd_remount`）。ARM（300 s）→ INFO で armed を確認 → `ngdev_probe_slave`（3 s）→ `ngdev_init`。失敗はどれも DISARM して「SD card not available (ARM failed: ...)」の画面（START で BIOS）、止まらない。**維持**：マウント中は毎フレーム、カードを読む前に `nm_sd_keepalive`（20 s ごとに INFO、ファームが終わらせていたら ARM し直す、ARM できなければマウントを I/O なしで捨ててエラー画面）。**END（DISARM）**：ゲームの起動（`52 82`／名前）の直前、BIOS へ戻る前、エラー画面から START、ネットワーク画面に入る前（netgd-recv のセッションが自分で ARM する）。いずれもマウントを外した後。
  - 読みだけ：`ngfs_mount_light`（`ngblk_readonly`、書き込みコマンドを出さない、外すときも flush しない）、走査と箱絵は `FA_READ` だけ、メニューはカーソルや INI を保存しない。
  - `tools/netgd-recv/src/dev_kos.c` `ngdev_init`（netgd-recv・netgd-mgr と共通）：`g1_ata_init` の前に上限つきの IDENTIFY（デバイス選択の後 1 ms、BSY 解除 3 s、IDENTIFY、DRQ／ERR を 3 s、256 語を読み捨て、STATUS を読んで INTRQ を消す、マスターに戻す）。答えなければ `g1_ata_init` を呼ばない。デバイスが見つからなかったときは `g1_ata_shutdown` で次にもう一度探せるようにする。
- Sonnet のレビュー（must-fix なし）を受けた修正：失敗した ARM は必ず DISARM（keepalive の INFO が一度失敗した後に古いセッションが残らないように）、長すぎる文言を短く（「ARM: device 1 silent」）、IDENTIFY の前の 400 ns 待ちとマスターへの明示的な戻し（retail 以外の機種）、`hk_before_session` でも解放、memalign 失敗時の shutdown。
- 試験：netgd-menu ホスト 116 件（+11 `TestSdwArm`：ARM → 走査、情報画面に sdw、ARM 拒否 → エラー画面、ARM 後もデバイス 1 無応答、起動前の DISARM（`52 82` の前に `E0 11`、mount_in_session 0）、BIOS 前の DISARM、起動失敗 → 一覧で再 ARM、keepalive とファームのタイムアウト後の再 ARM、一覧中の再 ARM 拒否、旧ファームは ARM しない、SDW=0 の b4 は「no disk」）。どれも未 ARM のデバイス 1 アクセス（実機なら停止）0。DISARM や keepalive を外すと 4 件が失敗することを確認。netgd-recv・netgd-mgr のホスト試験も通過。
- ビルド：DreamSDK R4 で `netgd-menu.elf`、警告なし。`_nm_sd_open`・`_nm_sd_keepalive`・`_nm_sd_end`・`_fw_sdw_arm`・`_fw_sdw_disarm`・`_fw_sdw_info`・`_ngdev_probe_slave`・`_fw_bus_enable` を確認。sha256 `b3525c1aa61b797e…`（kit の `H:\netgd-test\hwkit\menu\netgd-menu.elf` に上書き）。
- 信頼度：ホスト試験とコード。**実機未確認**（上限つき IDENTIFY の実際の時間、b4 の INFO による維持）。
- 実機の確認手順（ファーム b8i-v7n のまま）：GDmenu → dcload-ip → dc-tool-ip で `netgd-menu.elf` → (1) 一覧が出る（「Looking for ...」で止まらない。X の情報画面の features に `sdw`）、(2) 30 s 以上一覧に置いてからカーソルを動かす（箱絵が出る、止まらない）、(3) ゲームを選んで A → 起動してタイトルまで（ARM が残っていれば「Firmware error ... sense key 5」になる）、(4) 本体リセット → GDmenu が普段どおり（一覧・起動）。エラー画面が出たら文言を記録。
- 未決：ネットワーク画面（Y）で SDW の書き込みをした後はファームのフォルダ表が古いまま（リセットが要る）、`net_close` の失敗時の確認は b4 に無い `E0 08` を使う（FATAL になる、安全側）。
- 関連：`tools/netgd-menu/src/{nm_sd.c,nm_sd.h,nm_fwpos.c,nm_fwpos.h,nm_ui.c,nm_ui.h,nm_scan.c}`、`tools/netgd-recv/src/{dev_kos.c,ngdev.h}`、`tools/netgd-recv/test/{fwctl_sim.c,dev_file.c,simdisk.h}`、`tools/netgd-menu/test/{menu_host.c,run_tests.py}`、R215・R236。
- **実機（2026-12-06、cf0d894f として build/netgd-b4 にマージしたもの、dcload から、ファーム b8i-v7n）**：ARM は効いて一覧が出た。ところが CRAZY TAXI（一覧の 15 番目）を選ぶと GDmenu が起動した（dcload の最後は「arch: exiting the system to the BIOS menu」、エラー画面なし）。原因：b4 の `52 82 n` は**位置**（`run6h.rs` `gd_target`、B5v5：画像のある番号フォルダを昇順に並べた n 番目、0 = 起動フォルダ、無ければ断って今のディスクのまま）。netgd-menu はフォルダ番号を送っていた（旧ファーム `ide.rs` と同じ前提）。利用者のカードは 07 に画像が無く 150・0151・160〜 と飛ぶので、番号と位置がずれて別のディスク（またはメニュー自身の 01）になった。
- **修正（R237 追補）**：新しい `nm_fwpos.c`。VERSION の caps に OGFW か SDW があれば（b4 だけが立てる、旧ファームは 0x07）、起動の直前（カードがまだマウント中・ARM 中）にカードをファームと同じ規則で数え直す：ルートのディレクトリで 8.3 の短い名前が 2〜4 桁の数字（1〜9999、属性は問わない＝隠しフォルダも数える）、同じ番号は**ディレクトリ順で最初のもの**、その中に拡張子 GDI・CDI・CUE のファイルがあれば画像あり（`b4_card.rs` `folder_no`・`folder_has_image`）。メニューの一覧（01 を隠す、重複は桁の少ない方、CUE を知らなかった）は使わない。位置 = 1 +（番号がより小さく画像のあるフォルダの数）。決められないとき（名前だけのフォルダ：b4 には名前でのマウントが無い、読み誤り、ファームが画像なしと見る、同じ番号の別フォルダが先にある、番号フォルダ 2048 超）は「Cannot start … on this firmware」のダイアログで、`52 82` は送らない（推測で別のディスクを起動しない）。マウント後に今のフォルダを確かめる問い合わせは b4 に無い（`52 00` は起動語、E0 13 はセッション、`P_GD` は内部記録）ので、事前の数え直しだけで守る。CUE は製品の既定（`NETGD_B4_CUE=1`）を前提（VERSION にビットが無い）。あわせて一覧が CUE のフォルダを「CUE」のゲームとして出す（以前は「(empty)」で起動できなかった）。
- 試験の追加：`TestB4Positional` 7 件（利用者と同じ形のカード 01〜06・07 空・08〜17・150・0151・160・174 cue・176：15 → `52 82 0E`、0151 → `12`、174 → `14`、モデルは `--fwlist` の位置で実際に入るフォルダを返し `mounted` で確認。CUE の一覧表示、名前フォルダは断る、重複番号は 1 回だけ数える、選んだ方がファームの選ぶ方でなければ断る、旧ファームは番号のまま）。`TestSdwArm` の起動の試験を位置に合わせて更新。ホスト試験：netgd-menu 123 件、netgd-recv 67 件、netgd-mgr すべて通過。
- ELF（DreamSDK、警告なし、`_nm_fw_position` を確認）：sha256 `9b860a90fa6d2c8b82a29da62e06701e8d43e6c004b35fbc67dbca61ac0ca05c`、kit に上書き。Sonnet レビュー：ファームの規則と一致、指摘 2 件（重複番号で選んだフォルダとファームの選ぶフォルダが違うと黙って別のディスク → 断るように修正、CUE の前提 → 注記）。
- 実機の確認（再）：dcload から新しい ELF → CRAZY TAXI（15）を選んでタイトルまで、0151 と cue のフォルダ（174 など）も 1 つずつ、07 は「No image」のダイアログ、リセット → GDmenu が普段どおり。**実機未確認**。

### R238 BBA の PUT を速く：範囲を 2 つ重ねて送る（パイプライン）、範囲ごとのログ行をやめる、CRC を 4 バイトずつ（Opus、Sonnet レビュー、実機未確認）

- 担当：Opus（分析・実装）、Sonnet（レビュー）。ブランチ `feat/put-pipeline`（worktree `H:\OpenGDEmu-wt-pipe`、`build/netgd-b4` の cf0d894f から）、コミット e054dede・d4c78589。push・マージしていない。**実機未確認**（ホストの試験と DreamSDK のビルドだけ）。
- 問い：R235 の実機で 512 MiB の普通の PUT が 534 KiB/s（R231 の後）。カードだけなら 256 セクタの書きで 1,731 KiB/s（R217）。PC は 16 KiB の範囲を 1 つ送って答えを待ってから次を送る。受信窓・範囲の大きさ・パイプラインのどれで速くできるか。
- KOS の TCP（DreamSDK の KOS 2.3 `kernel/net/net_tcp.c`。netgd-mgr は直していない素の TCP をリンク。tcpfix は netgd-menu・g2bench だけ）で読んだこと：
  - `SO_RCVBUF` は 256〜65,535 B に丸める（`setsockopt`、1,600 行付近）。**窓の拡大（window scaling）は無い**（SYN のオプションは MSS だけ、2,080 行付近）。listen の前に付けると accept したソケットが受け継ぐ（`rcvbuf_sz`）。netgd-mgr は `plat_kos.c` の `mgr_sock_listen` で 20,480 B（`NM_NET_RCVBUF_DEFAULT`）。
  - **遅延 ACK は無い**：データのセグメントごとに、その時の `rcv.wnd` で ACK を 1 つ返す（`process_pkt`、2,690 行付近）。`recv()` で窓が開いても ACK を送らない（R178 の不具合 2）。順番違いのセグメントを続きとして積む（R178 の不具合 1）。送信はすぐ出る（`net_tcp_sendto` → `tcp_send_data`）、送信バッファは既定 8 KiB。
  - BBA の受信リング 16 KiB は割り込みの中で取り出す（`broadband_adapter.c` の `rx_finish_enq` が `thd_schedule(true)`）ので、アプリの CPU の使い方では溢れない。溢れるのは PC が窓いっぱいを一気に送るとき（R178：窓 20 KiB ≈ 14 セグメントが損失なしの上限、窓 64 KiB で壊れた）。
- 1 範囲（16 KiB）の時間の内訳（実機で測っていない推定。534 KiB/s = **30 ms/範囲**）：
  - ネット：R189 の 16 KiB × 1（CRC なし）2,050 KB/s → 約 8 ms（往復込み）。
  - 範囲の CRC（`X-CRC32` の照合、1 バイトずつの表）：R189 の CRC あり・なしの差 → 約 2.8 ms。
  - カードの書き：128 KiB を 1,731 KiB/s で 74 ms、8 範囲に 1 回 → 平均 9.2 ms。
  - **ログ 1 行**：単体起動（GDmenu から）では KOS の dbgio が SCIF（115,200 bps、フロー制御なし、`scif_write` は FIFO の空きを空回りで待つ）。範囲ごとの `HTTP PUT /api/sd/file?path=...&offset=...&size=... 200`（約 85 文字）で約 **7 ms** ハンドラが止まる（FIFO 16 文字を引いて約 6 ms）。dcload から起動したときは dbgio を切っているので無い。
  - 残り約 4 ms：HTTP の解析、本体の malloc・コピー、PC の折り返し（Python）、スレッドの切り替え（KOS の `thd_sleep(1)` で待つ受信）。
- 退けたこと：
  - **受信窓を 64 KiB に**：素の KOS では PC の一気送りがリングを溢れさせ、順番違いを積んでストリームが壊れる（R178）。tcpfix をリンクしても、実機の生のネットは 16 KiB × 1 の 2,050 → 64 KiB × 2 の 2,305 KB/s（+12%、R189）しか伸びず、製品では未試験。
  - **範囲を 64 KiB に**：窓より大きい本体は窓の更新が無いので止まりかける（R175/R178：4〜6 KB/s）。tcpfix なしでは不可。
- 変えたこと：
  1. **PC のパイプライン**（`tools/netgd/netgd/client.py` の `PutPipeline`・`_PipeConn`、`ops.py` のイメージ・ジョブ）：ファイルのアップロードの `offset>0` の範囲と、イメージ・ジョブの範囲を、専用の keep-alive の接続で **2 つまで答えを待たずに**送る（http.client は答えの前に次を送れないので生のソケット、答えは 1 つの読みバッファで順に読む）。`offset=0`（確保・G7 の許可）と再開の問い合わせは今までどおり 1 つずつ。成功でない答え・違う `have`・切れた接続では、後ろの答えを読み切り（後ろの範囲を DC が受け取っていればその成功を使う）、接続を閉じて、今までの扱いに戻る。数は `GET /api/info` の `limits.put_inflight`、無い DC は `keep_alive` が true なら 2（keep-alive の版はどれも続けて届いた要求を順に処理する：57ed2ba4 から。古い netgd-mgr でも効く）。`--put-inflight N`・`NETGD_PUT_INFLIGHT`（1 で今までどおり）。
     - 窓 20 KiB のままで 2 つ重ねて安全な理由：範囲（16 KiB + ヘッダ）1 つは窓に丸ごと入る。DC は範囲を読み終えてから答え（窓の知らせを兼ねる）を出し、PC の 3 つ目はその答えの後。だから DC が待っている範囲の残りを、PC が閉じた窓の前で待つことはない（持続タイマー待ちにならない）。PC の一気送りは窓（20 KiB）以下のままで、リングの条件は今と同じ。Sonnet も KOS のソースで同じ結論。
  2. **DC：範囲ごとのログ行をやめた**（`mgr_http.c`、`rs->quiet`）：ファイルを終えない `offset>0` の PUT・イメージの範囲、`offset>0` の GET の範囲。`offset=0`・最後の範囲・エラーは今までどおり書き、次に書く行に `(+N range answers not logged)`。`limits.put_inflight = 2`（`mgr.h` の `MGR_PUT_INFLIGHT`）。
  3. **CRC を 4 バイトずつ**（`netgd-recv/src/crc32.c`、slicing by 4、表 4 KiB、値は同じ。リトルエンディアンのとき、整列までは 1 バイトずつ）。netgd-recv を使う全ツールに入る。SH4 の `ng_crc32` は 0x170 B（4 段の版が入ったことを `sh-elf-nm` で確認）。
  4. 仕様 `docs/design/netgd-manager.md` §3.1・§3.5（`put_inflight`）・§3.6（新設）・§14、`tools/netgd/README_ja.md`。
- 期待（推定、実機で測っていない）：ログ行で −6 ms、CRC で −1.5 ms 前後、パイプラインで次の範囲の受信（約 8 ms）と PC の折り返しが DC の処理の裏に入る（ただし 74 ms のカード書きの間に先に入れられるのは窓 1 つ分）。1 範囲 30 ms → 15〜20 ms、**約 800〜1,050 KiB/s（534 の 1.5〜2 倍）**。古い netgd-mgr（ログ行あり）に新しい PC だけなら、パイプラインの分だけ（+10〜25%）。この後の律速は 128 KiB ごとのカードの書き（74 ms）で、次の手はカードの書きと受信を重ねる（書きのスレッドと 2 つのバッファ。`g_sd` の扱いの設計が要る）。
- DC → PC（GET・読み戻し）：範囲 256 KiB、DC の送信バッファは KOS の既定 8 KiB のまま（`SO_SNDBUF` は変えていない、未計測）。`offset>0` の GET の範囲のログ行は無くなった。verify は DC の中だけ（ネットを使わない）。
- Sonnet のレビュー（e054dede）：カードのデータを壊す道・窓の止まりは見つからず。指摘を直した（d4c78589）：(1) **最後から 2 つ目の範囲の答えが失われ、最後の範囲は後ろで受け取られてファイルが完成していると、送り直しが `have 0` を受けて offset 0 からやり直す**（上書きなしなら `exists` で失敗）→ パイプラインの深さ分の終わり近くでも「もう全部あるか」（stat・大きさ・verify）を確かめる。(2) DC が閉じた使い回しの接続で 1 回分の再試行を使う → 何も答えのないまま切れたら 1 回だけ黙って開き直す（`_once` と同じ）。(3) 後ろの答えの待ちは 1 つ 5 s まで。
- 試験：netgd-mgr `make -f Makefile.host CC=gcc test`：unit 478（+5 `t_crc_slices`：1 ビットずつの CRC と、整列 0〜7・長さ 0〜40・16 KiB・続けた計算で一致）、store 27、fuzz 200,000、HTTP 31 件 OK（CDI ありで skip なし。新しい `test_17b_pipelined_put`：生のソケットで 2 つ重ね、途中の CRC 誤り → 後ろが `offset_mismatch`（`have`）、1 範囲と半分を送って切断 → 丸ごとの範囲だけ受け取り、再開の問い合わせで `have`、残りを 2 つ重ねて 201・CRC 一致・読み戻し一致、ログに `range answers not logged`、PC のクライアントで 2 MiB（連続の道）と 200 KiB（FIL の道）を `put_depth()==2`・最大 2 つ重ねで送って読み戻し一致）。`make -f Makefile.host powercut`（既定のスイープ、e054dede の DC 側）：8 件 OK（2,238 s）。netgd-recv `py -3 test/run_tests.py` 67 件 OK。tools/netgd 306 件（1 skip）OK（新しい `tests/test_pipeline.py` 17 件：DC の `limits` からの数・古い DC は 1 つずつ・小さいファイルは重ねない・途中の CRC 誤り・切断・答えの喪失・最後の答えの喪失・最後の 2 つの答えの喪失・再開・全体 CRC の誤りからのやり直し・再試行の上限・使い回しの接続の切断・イメージ・ジョブ（重ね・途中の切断・途中の CRC 誤り）。偽の DC に keep-alive のモード、`cut_puts_after`・`cut_every_put`・`swallow_answers`）。DreamSDK で `build.ps1 -Cdi`：警告なし。CDI・ELF を `H:\netgd-test\hwkit\mgr-pipe\`（リポジトリの外、SD には置いていない）：`netgd-mgr.cdi` sha256 9a420e0d…、`netgd-mgr.elf` 47a9130a…、`name.txt`、`NETGD-MGR.TAG`。ゲームのデータは使っていない。
- 実機で測ること（R235 と同じカード・同じ合成ファイル `H:\netgd-test\hwkit\files\big-512MiB.bin`、crc32 50C4453B。PC は worktree の新しいクライアント：`cd H:\OpenGDEmu-wt-pipe\tools\netgd`）：
  1. 新しい netgd-mgr を空きフォルダへ：旧 netgd-mgr（178）を起動して `py -3 -m netgd install-mgr H:\netgd-test\hwkit\mgr-pipe\netgd-mgr.cdi --slot <空き番号>`（A で許可）→ Dreamcast をリセットしてそのフォルダから起動（単体起動、ログ行の効果は単体起動でだけ出る）。
  2. `Measure-Command { py -3 -m netgd put H:\netgd-test\hwkit\files\big-512MiB.bin /<フォルダ>/speed.bin --overwrite }` → KiB/s を R235 の 534 と比べる。
  3. 同じ DC で `py -3 -m netgd --put-inflight 1 put ...`（重ねない）も測り、パイプラインの分とログ・CRC の分を分ける。できれば旧 netgd-mgr（178）に新しい PC（`--put-inflight 2`）も。
  4. `py -3 -m netgd verify /<フォルダ>/speed.bin --crc32 50C4453B`で一致。2 MiB（`rnd-2MiB.bin`）の PUT とイメージ・ジョブ（cue の送信）も 1 回ずつ流して止まらないこと・verify OK。
  5. 遅くなった・途中で止まった（数秒の停止が繰り返す）なら、窓の止まり（持続タイマー待ち）の疑い：`--put-inflight 1` で元の速さに戻るかを見て、結果を LOG に。
- 関連ファイル：`tools/netgd/netgd/client.py`・`ops.py`・`cli.py`、`tools/netgd/tests/test_pipeline.py`・`fake_dc.py`、`tools/netgd-mgr/src/mgr.h`・`mgr_http.c`・`mgr_sd.c`・`mgr_image.c`・`mgr_core.c`、`tools/netgd-mgr/test/test_http.py`・`test_unit.c`、`tools/netgd-recv/src/crc32.c`、`docs/design/netgd-manager.md`。

### R239 SD の読み誤りのあと CMD18 に戻す（上限つきの戻し・段階的な待ち）（Opus、Sonnet レビュー）

- 担当：Opus（設計・実装・ホスト試験・ビルド）、Sonnet（レビュー）。ブランチ fix/cmd18-recover（build/netgd-b4 cf0d894f から、push しない）。実機・probe-rs・dc-tool-ip には触れていない。
- 問い：自動モードでは、まとめ読み（CMD18、`card::read_sectors`）が 1 回失敗する（HSMCI の DCRCE / DTOE / OVRE / UNRE、CMD18 の応答の CRC）と、電源を切るまで CMD17 に落ちたままになる（`SD18_OFF`、R214 T2 `fallback=2218`、`read-mode-default.md` §4.3・§8 の 4）。一時的な誤りが 1 回あるだけで、そのセッションはずっと 1 ブロック読みの速さになる。
- 結論（設計）：純粋部 `psload::b7rob::Sd18`（状態機械）をファームが使う。
  - 誤りによる停止は「1 打」と数える。CMD17 で誤りなく **128 / 512 / 2,048 セクタ**（打数 1 / 2 / 3）読んだら CMD18 に戻す。**4 打目**でこの電源投入の間は止めたまま。
  - CMD18 が止まっている間に CMD17 が失敗すると、待ちは最初から数え直す。
  - CMD18 に戻ってから誤りのないまとめ読みが **4,096 回**続いたら、次の誤りの前に打数を 0 に戻す。まれな誤りしか出ないカードは、ずっと CMD17 にはならない。
  - 遅いまとめ読みの見張り（`b7::gather_slow`）が止めたときは、これまでどおり止めたまま。
  - データの道は変えていない。失敗したまとめ読みは、すぐにそのセクタを CMD17 で読み直す。`SdRec` の読み直し・再初期化、`win_load_rec` / `win_rec` の意味も同じ。
  - 速い道：誤りがなければ `SD18_OFF` を 1 回見るだけで、これまでと同じ。フックは停止の分岐と CMD17 の腕（止まっている間・トラックの端）にだけある。機械語はレジスタの割り当てが変わるが、`win_load` は 20 命令短くなった。
  - トラックに入っていないセクタの CMD17 の失敗は、カードのせいではないので待ちを戻さない。
- スイッチ：
  - `NETGD_B7_SD18_REC=0`：これまでのふるまい（A/B 用）。
  - `NETGD_B7_SDERR_MAX=N`：注入を最初の N 回だけにする（`inj_due_cap`）。`win_load_rec` と `win_prefetch` は同じ判定を使う。
  - 注入で失敗させた読みは、本物の誤りと同じようにゲートに効く。CMD18 が動いていれば 1 打、止まっていれば CMD17 の失敗として待ちを数え直す（`sd18_inj`）。生セクタの読み（`var()`）では効かせない。
- 行：`PF b4 sdm off strikes= wait= back=`（停止のたび）、`PF b4 sdm back n= strikes=`（戻ったとき）。要約の `PF b4 sdm …` に `on= strikes= back=`。
- 試験：psload `tests/b7rob.rs` に 11 件を足した（全 23 件、psload 全体も通過）。
  - `Sd18` の単体試験：誤りがなければ何も変わらない。SD=17 は戻らない。待ちは 128/512/2048 で 4 打目に止まる。CMD17 の失敗で数え直す。遅いときと `REC=0` は止めたまま。4,096 回で許す（境目と数の一周も）。注入の上限。
  - 窓の読みのモデル `Sim`（`win_load` ＋ `read_sectors` ＋ `win_load_rec` の注入を `read_with_rec` で再現。読み直しと再初期化も本当に読む）では、全セクタのデータが毎回正しいことを確かめた：
    - 誤りなし：すべて CMD18。
    - 一時的な誤り 1 回：旧ではずっと CMD17、新では 129 セクタ後に CMD18 に戻る。
    - CMD18 がずっと壊れている：失敗するまとめ読みは 4 回だけ。
    - 5,000 回に 1 回の誤り：毎回戻る。
    - 注入 N=50：2 回戻ったあと、3 打目の待ち（2,048）が次の注入で毎回やり直しになり、止まったまま。N=100 なら 4 打目で止める。
    - N=50 MAX=2：戻る（CMD17 は 128+60+512 セクタ）。同じ注入で `REC=0` なら最後まで CMD17。
- Sonnet のレビュー（must-fix なし）を受けて直したこと：
  - モデルが注入の読み直しを再現していなかった → `read_with_rec` で回すようにした。
  - 注入の読み直しで読めた CMD17 セクタが待ちに数えられていた → 注入で失敗させるたびに待ちを数え直す。
  - トラックの外で待ちが戻っていた。
  - 生セクタの読みに注入が効いていた。
  - 残したこと：`strikes` を 0 に戻すのは次の停止のときなので、要約の値は古いことがある（表示だけ）。
- 大きさ（`b4,resident`、DIR=01 NOP=auto RD=v7n、RTT 4096）：
  - イメージ 113,152 → **113,664 B**（512 B の 1 段、上限 114,176、残り 512 B）。text+data（Berkeley）113,056 → 113,568。
  - コードは `sd18_trip` 約 210 B、`sd18_cmd17` 約 180 B、要約の行が 78 B 増えた。bss は +16 B。
  - b4 単体 92,396、注入ビルド（SDERR_N=50 DIAG SDW=0）108,464（イメージ 108,544）。
- 試験用 OGF：`H:\netgd-test\hwkit\fw-cmd18\`（リポジトリの外、114,688 B に詰めたもの、OK for SAM3U2E）。
  - `NETGD-cmd18.OGF`：製品の設定、タグ cmd18。sha256 `0d28416e9b80c777…`
  - `NETGD-cmd18-inj2.OGF`：SDERR_N=50、SDERR_MAX=2、DIAG、SDW=0。sha256 `e00684b064db5931…`
  - `NETGD-cmd18-inj2-old.OGF`：上と同じで REC=0。sha256 `efd2735344800ae8…`
  - `NETGD-cmd18-inj50.OGF`：SDERR_N=50、上限なし。sha256 `b6a58284bda397e7…`
  - 書き込みはしていない。
- 実機の確認（RTT なしで見える形。まだ試していない）：
  - 注入の 2 回は、窓の読みの 50 回目と 100 回目、つまり GDmenu の一覧か起動の早いうちに来る。ファームは DC のリセットでは初期化されないので、旧のふるまいならその後のゲームはずっと CMD17 になる。
  - 手順：(A) `cmd18-inj2-old`、(B) `cmd18-inj2`、(C) `cmd18` を順に BBA（netgd-ogfput）で入れる。どれも電源を入れ直してから、同じゲーム（Crazy Taxi など、ロードの長いもの）を GDmenu から起動し、タイトルが出るまでと、ゲームの中の 1 回のロードの時間をストップウォッチで 2 回ずつ測る。
  - 期待：B ≒ C、A は目に見えて遅い。B で 2 回目の注入は再初期化（約 120 ms）を通るが、止まらない。
  - 任意：`cmd18-inj50` では止まらないこと（8 回目ごとの「救わない」注入で約 10 s の待ちが出るのは R214 のとおり）。
  - 最後に製品の OGF に戻す。
- 信頼度：ホスト試験とビルドで確認。**実機未確認**（本物の CMD18 の誤りのあとで戻ったときのふるまい、R214 T2 で再初期化のあと CMD18 が失敗し続けたかどうか。そうなら 4 打で止まる）。
- 関連：`common/psload/src/b7rob.rs`、`common/psload/tests/b7rob.rs`、`mcu/netgd/src/{b4_card,b4_srv}.rs`、`docs/research/read-mode-default.md` §4.3・§8、R214・R226。

### R240 実機試験の前のバグ探し：R237 の netgd-menu（位置・ARM）と R239 の CMD18 の戻し（Opus、Sonnet レビュー）

- 担当：Opus（調査・修正・試験・ビルド）、Sonnet（レビュー）。ブランチ fix/pre-hw2（build/netgd-b4 62d00648 から、push しない）。実機・BBA・dc-tool-ip・probe-rs には触れていない。
- **見つけたバグ（1 件、修正）**：`nm_fwpos.c` の位置の数え方が FatFs の名前を通していたため、ファームと違うカードがあった。
  - FatFs は 8.3 名の途中の空白を落とす（「01 5」→「015」、ファームはフォルダ 01 と読む）。属性 0x08 を含むディレクトリ（0x18・0x1F など）を FatFs は一覧に出すが、ファームは飛ばす。最初のクラスタが 0 のフォルダを FatFs はルートとして開く（ルートに GDI があれば「画像あり」）。
  - どれも数がずれると**別のディスクが起動する**（例：01 5（画像あり）・02・03・04（0x18）・05・06（クラスタ 0）・ルートに X.GDI・07 のカードで、07 はファームでは 5 番目、旧コードは 6 を送る）。普通の OS が作るカードでは起きない（壊れた・特殊なエントリだけ）。重さ：中（まれだが結果が誤起動）。
  - 修正：ルートとフォルダをセクタ単位で生のまま読む（`b4_card.rs` の `walk_dir`・`folder_no`・`folder_has_image`、`fat.rs` `fat_next`、`geom.rs` `link`・`dir_max_hops` の移植）。メニューのフォルダは FatFs で開いた最初のクラスタで突き合わせる（番号がファームと違えば「番号フォルダでない」、先に同じ番号があれば「同じ番号」で断る）。FatFs が名前で開けないフォルダ（「015」）は読み誤りではなく「番号フォルダでない」。書き込みは無し（`ngblk_read` だけ）。
- **性質の試験（新規）**：`common/psload/examples/fwpos_oracle.rs`（ファームの歩き方の写しと `run6h::gd_target` そのもの）を正解とし、`run_tests.py` `TestFwPosProperty` で生のエントリを書いたランダムなカード（隠し・システム・LFN・大小文字ビット・削除・0x00 の終わり・重複番号・桁の違う同じ番号・16 を超えるフォルダ（GD_BATCH の数回分）・空白入りの名前・0x18 類・クラスタ 0・番号のようなファイル名）で、メニューの全フォルダについて「OK なら位置 n でファームが起動するのがまさにそのフォルダ」「ファームが起動できるのに断らない」を確かめる。3,000 枚で通過（既定 150 枚）。旧コードは 2 件とも失敗（読み誤りと誤った位置）。`menu_host fwpos` を追加。
- **調べて問題なしとしたもの（R237）**：
  - ARM/DISARM：52 82・BIOS・ネットワーク画面・エラー画面の START のどの道でもマウントを外して DISARM。ダイアログ中も keepalive は続く。keepalive（20 s）とファームの無通信タイムアウト（300 s、INFO も通信に数える）。ファームがセッションを終えるのは DISARM・タイムアウト・リセット・ARM 失敗だけなので、走査や箱絵の途中で切れることはない。
  - `dev_kos.c` の上限つき IDENTIFY：ERR/DRQ まで待ち、STATUS で INTRQ を消し、マスターに戻す。g1 のセマフォを持つ間だけ。KOS の cdrom は割り込みを使わない。netgd-mgr（ARM ごとの probe → 初回だけ ngdev_init）・netgd-recv（ARM → probe → ngdev_init）とも順序は変わらない。`g1_ata_shutdown` は装置があるときだけ FLUSH CACHE（データの書き込みではない、失敗の道だけ）。
  - 読みだけ：FatFs が CTRL_SYNC を出すのは書きの道だけ、`ngfs_unmount` は readonly なら flush しない、`ngblk_write` は -1。
  - 未決のまま：b4 で `net_close` の失敗時に `E0 08` を使うので FATAL（安全側、R237 の未決のとおり）。
- **R239（CMD18 の戻し）**：バグなし。
  - `G18` は main だけ（割り込みからの読みは無い）。数の一周は `wrapping_sub`。`gather_slow` は永久停止のまま。`REC=0` の製品ビルドは旧と同じ。注入ビルドの `REC=0` は注入を本物の誤りとして扱う（A/B のための設計どおり）。データの道（失敗した窓は空）は変わらない。
  - 試験：`tests/b7rob.rs` に `Sim2`（CMD17 の誤りも、本物の失敗も `read_with_rec` を通す）で 7 件を足した。連続した誤り、戻った直後の誤り（4 打で止まる）、待ちの最後のセクタの CMD17 の誤り、4,095 / 4,096 の境目、CMD17 と CMD18 が交互に失敗、300 種のランダム（打数の上限・止まったら戻らない・誤りなしなら何も変わらない）、`REC=0`。全部通過（b7rob 30 件、psload 全体も通過）。
- Sonnet のレビュー：must-fix なし（C の歩き方はファームの正確な移植、誤った OK は見つからない、読みだけ）。should-fix のうち、試験で OK になった数の下限（全部断る壊れ方を見逃さない）を追加、`Sim2` の意味のない `g_while_off` の確認を削除。残したこと：オラクルと `Sim2` はファームの写しなので、ファームが変わったら追従が要る。FAT の鎖の異常・読み誤り・複数クラスタのフォルダはランダム試験に無い。
- 試験：netgd-menu 126 件（+3）、netgd-recv 67 件、netgd-mgr ホスト、psload `cargo test`、`tools/ci-local/run.sh --only builds,tests`。
- ビルド：
  - `netgd-menu.elf` sha256 `dd7d1b3542f5efddb8fb29ac3b29d308f88494d7d88ecc07626188a6c1501ad9`（3,204,972 B、kit の `H:\netgd-test\hwkit\menu\` に上書き）。
  - `netgd-mgr.cdi` sha256 `9779b957a37c1a34…`（6,338,537 B、ソースの変更なし、kit は置き換えていない）。
  - ファームは変更なし。製品の設定（b4,resident、DIR=01 NOP=auto RD=v7n）でイメージ 113,664 B（上限 114,176）。R239 の 4 つの OGF も作り直して大きさを確認（同じ大きさ、ビルドは同一バイトにはならない）。kit の `fw-cmd18\` は置き換えていない。
- 実機の確認（R237 の手順に追加）：位置の数え方が変わったので、CRAZY TAXI（15）・0151・cue のフォルダ（174）を 1 つずつ起動してタイトルまで。**実機未確認**。
- 関連：`tools/netgd-menu/src/{nm_fwpos.c,nm_fwpos.h}`、`tools/netgd-menu/test/{menu_host.c,run_tests.py}`、`common/psload/examples/fwpos_oracle.rs`、`common/psload/tests/b7rob.rs`、R237・R239。

### R241 実機試験の前のバグ探し：R238 のパイプライン・DC の HTTP の区切り・4 バイトずつの CRC（Opus、Sonnet の独立レビュー）

- 担当：Opus（調べ・試験）、Sonnet（コードだけを渡した独立レビュー）。ブランチ `fix/pre-hw3`（worktree `H:\OpenGDEmu-wt-debug3`、`build/netgd-b4` の 3742dae9 から）。push・マージしていない。実機・BBA・dc-tool-ip には触れていない。
- 結論：**直すべきバグは見つからなかった**。コードの変更はなし、試験を 2 つ足した。
- KOS 2.3 の TCP（DreamSDK の `kernel/net/net_tcp.c`）で確かめたこと：
  - `recv()` は `rcv.wnd` を増やす（1,257 行付近）が ACK は出さない。答えのセグメントは送るときの `rcv.wnd` を載せる（2,077・2,179 行付近）。
  - DC が範囲 N を読み終えて答えを出すと、PC の知る窓の右端は「N の終わり + 20 KiB」以上になる。範囲（16 KiB + ヘッダ約 300 B）が窓に入る限り、DC が待つ範囲の残りを PC が閉じた窓の前で待つことはない。深さ 2 でも 3・4 でも同じ。
  - 窓が 0 になる（バッファ 20 KiB が満ち、持続タイマーが動く）のは毎回起こりうる。ただし次の答えが窓を開けるので止まらない。
  - 捨てのモデル（KOS の窓 + `http_one` の読み方 + PC の深さ D、乱数で 300 回 × 40 範囲）でも止まりはなかった。
  - PC の一度の送りの最大は、深さ 1 で約 16.7 KiB、深さ 2 で窓いっぱいの **20 KiB**。R178 の「損失なしの上限 20 KiB」の中には入るが、余裕はなくなった（下の残りの心配）。
  - `close()` は FIN を送り、RST は送らない。早い誤り（400・411・431・403）で読まれずに残った後ろの範囲は、PC から見ると「答えのあと切断」になる。
- 古い netgd-mgr（1ee48b3d、フォルダ 178）：
  - `mgr_http.c` は keep-alive が入った 57ed2ba4 から R238 まで、ルート表のほかは同じ。重ねた要求の続き（`*have`・`more`）、本体の読み（`want - bh` までしか読まない）、keep-alive も同じ。
  - `plat_kos.c` の受信窓 20,480 B（`NM_NET_RCVBUF_DEFAULT`）も同じ。
  - だから **`put_inflight` の無い keep-alive の DC で既定 2 のままにした**（1 に戻す理由が無い）。
- HTTP サーバの区切り：
  - 2 つの要求が 1 回の `recv()` に入る場合：`more` を次の要求の頭へ移す。小さい本体なら次の本体まで入るが、それも正しく扱う。
  - ヘッダが途中で切れる場合：`got>0` の道で続きを読む。
  - 範囲 N が `crc_mismatch` や `offset_mismatch` でも、本体は読み終えてから答えるので、流れはずれない。後ろの範囲は順に `offset_mismatch`（`have`）を受ける。
  - G7 の A の許可は offset 0 だけで、offset 0 は重ねない。
  - `rearm_needed`・`session_ended`・持ち主の固定は、型つきの誤りとして上がる。
- PC（`PutPipeline`）：
  - 失われた答え・後ろの範囲の成功（drain）・使い回しの接続が切れていた場合・ファイルの切り替え（イメージ・ジョブの key）を読んだ。
  - 範囲を 2 回書く・飛ばす・順を変える道は無い。DC の `up.have == off`（イメージは `im.have[next]`）でしか書かない。
  - 最後の X-File-CRC32 は、`put_file`・ops のどちらも付けている。
- CRC（slicing by 4）：
  - SH4 の `recv_crc32.o` を `sh-elf-objdump` で見た。`mov.l @r10+` は 4 バイト整列のあとの道だけにある（`tst #3` の後）ので、整列していない 32 ビットの読みは無い。
  - ビッグエンディアンでは `#if` で 1 バイトずつだけになる。
  - 表を 2 つのスレッドが作っても同じ値を書くだけ。
- 足した試験：
  - `test_unit.c` `t_crc_slices`：整列 0〜7 × 長さ 0〜1,024 × 初期値 3 つ、乱数の 2,000 回（始まり・長さ・分け目）を 1 ビットずつの CRC と比べる。
  - `test_http.py` `test_17c_pipelined_framing`：1 回の送りに丸ごと 3 要求（700 B の範囲）、1〜7 バイトに切った 2 要求（ヘッダの途中で切れる）、CRC 誤りの範囲 + その後ろの範囲 + GET を 1 回で送る（422 → 409 `have` → 200、同じ接続が続く）、残り 4 つで 201・CRC 一致・読み戻し一致。
- 試験の結果：
  - netgd-mgr `make -f Makefile.host CC=gcc test`：unit 478、store 27、fuzz 200,000、HTTP 32 件 OK。
  - quick powercut OK。
  - tools/netgd 306 件 OK（skip 1）。
  - netgd-recv `test/run_tests.py` OK。
  - netgd-menu `test/run_tests.py` 123 件 OK。
- CDI：
  - `H:\netgd-test\hwkit\mgr-pipe\` を作り直した（DC のコードは R238 と同じ）。
  - `netgd-mgr.cdi` の sha256 は `8bd4928024b9dc89e8aeb377fafb8d320dd3d79ca3902ecff8e625209546efd1`。
  - `netgd-mgr.elf` の sha256 は `2247aec7552dfe601c66ff999235e9a621d9dc8ab1264cc610cdfad2237778fd`。
- Sonnet のレビュー：must-fix なし。小さい指摘は次の 3 つで、どれも直さなかった。
  - (1) 403・411・431 は後ろの本体を読まずに閉じる。KOS は FIN なので答えは届く。最悪でも `ConnectError` で数回やり直すだけ。
  - (2) 使い回しの接続の 1 回のやり直しは、DC の `have` の照合で守られている。
  - (3) `--put-inflight` 3・4 は利がなく、drain が最大 5 s × 深さになる。上限 4 のまま残した。
- 残りの心配（実機で見ること）：
  - 深さ 2 では、PC の一度の送りが窓いっぱい（20 KiB、約 14 セグメント）まで届く。カードの書き（74 ms）の間にも届く。BBA のリングが溢れて順番違いが積まれると（R178）、範囲の CRC で 422 → 切断 → やり直しになる。データは壊れないが遅くなる。
  - R238 の手順 5（`--put-inflight 1` で比べる）で、遅くなったり止まりが繰り返したりしないかを見る。

### R242 netgd-menu の引き渡しのリセットで GDmenu に戻る：`52 82` のあとの最初の DC_RSTn は `reset_goto` にしない（Opus）

- 担当：Opus。ブランチ `fix/rst-grace`（worktree `H:\OpenGDEmu-rst`、`build/netgd-b4` の 219a6fda から）。push・マージしていない。実機・probe・dcload には触れていない。
- 実機で見たこと（2026-12-06）：
  - netgd-menu（`tools/netgd-menu`、GDmenu から dcload-ip で起動した KOS）が `52 82 15` を送って OK を受ける。そのあと KOS の `arch_menu()` でも `arch_reboot()`（0xA0000000 へ飛ぶ）でも、選んだゲームでなく **GDmenu（フォルダ 01）** が起動した。
  - START →「BIOS メニューへ」（`52 82` なし）でも GDmenu が自動で起動した。
  - カードの GDEMU.ini は `reset_goto = 1`。
- 原因：
  - 引き渡しで DC_RSTn が落ちる（ラッパーの W_RST 0x16 の数）。`health()` が `rst_pend` を立て、`rst_goto` が `reset_goto` のフォルダ 01 をマウントし直していた。
  - GDmenu のフックの下で起動した KOS の `arch_menu` は、システムのベクタを通ってハードのリセットになると考えている（R208：GDmenu から起動したゲームの ABXY+Start は DC_RSTn、直接起動したゲームでは DC_RSTn なし）。
  - GDmenu 自身の起動は DC_RSTn を出さない（R208）ので、今まで問題にならなかった。
- 直し方（案 a）：
  - `52 82` が GOOD で答えたとき（マウントした、または同じフォルダで GOOD）、その時刻を覚える（`T_GD`、`serve` の `gdemu_switch` の後）。
  - 次の DC_RSTn の落ちが 8 s 以内なら `reset_goto` に戻さない。ログは `PF b4 rst goto skip after gd`。
  - 覚えた時刻は DC_RSTn の落ちのたびに消す。だから 2 回目のリセット（ゲーム中のリセット → GDmenu）は今までどおり。
  - 判定は純粋な関数 `psload::b7ini::rst_skip(goto, t_gd, t_fall)`、窓は `GD_GRACE_MS = 8_000`。
  - `52 81`（GDmenu の一覧の送り）と、失敗した `52 82`（CHECK）では覚えない。
- 8 s にした理由：
  - KOS の終わりとリセットは `52 82` の答えから 1 s もかからないはず（実測はしていない）。
  - 新しいゲームの最初の 8 s に人がリセットを押すと、そのゲームがもう一度起動する（1 回だけ）。
  - 49.7 日（ms の数の一周）リセットが無いまま残った印は、窓に入ると 1 回だけ飛ばしうる。実害はないので消す道は足していない。
- リセットの道のほかの処理は変えていない：
  - `srst`：CD-DA の停止、SECNR の書き直し、RESET_SEEN の消去。
  - `health`：SD 書き込みセッションの終わり（`sdw::on_dc_reset`）、ボタンの窓の取り消し（`sw.cancel`、`52 82` が `sw.clear` 済みなので普通は何もしない）。
  - 飛ばしたときは `rst_goto` を通らないので、窓・UNIT ATTENTION・ディスク交換の知らせは出ない。
  - ドライブは `52 82` の `drv_new`（standby、sense なし、電源投入と同じ形）のまま。BIOS は電源投入のときと同じように新しいディスクを読む。
- 大きさ（製品の設定：`b4,resident`、`NETGD_B4_DIR=01`、`NETGD_B4_NOP=auto`、`NETGD_B8_RD=v7n`、`DEFMT_RTT_BUFFER_SIZE=4096`）：
  - 前（219a6fda）：.text 106,120 B、.data 904 B、イメージ 113,664 B。
  - 後：.text 106,180 B（+60）、.data 904 B、イメージ 113,664 B（上限 114,176 B、残り 512 B のまま）。
  - 最初の形（印を `Srv` の `Option<u32>` に置き、`gdemu_switch` の中の 2 か所で立てる）は `run_inner` が +200 B 太って、イメージが 114,176 B（残り 0）になった。印を静的変数にして、`serve` の 1 か所で立てる形にした。
- 試験：
  - `common/psload/tests/b7ini.rs` `rst_skip_after_host_switch`：窓の中・外・ms の一周・2 回目のリセット・切り替えなし・`reset_goto` なし。
  - psload の全試験 413 件 OK。
  - ci-local `--only builds,tests`：19 件 OK、FAIL 0（build-netgd* 6 構成、test-common-psload を含む）。
- 実機用（書き込みはしていない）：
  - `H:\netgd-test\hwkit\fw\NETGD-rstgrace.OGF`（114,688 B、詰め物あり）。sha256 は `553a60179f05a6a9e08b0b68062617d9886d035b51d756d2bac007c1d3069c53`。
  - `H:\netgd-test\hwkit\ogfput\netgd-ogfput-rstgrace.elf`（`/pc/netgd-test/hwkit/fw/NETGD-rstgrace.OGF` を読む）。sha256 は `7140e8b594d8b3fe75c765ee7d1e4cb6db60904c44c8d46ef9f4de169ec99af6`。
- 実機で見ること：
  - netgd-menu で別のフォルダを選ぶ → `arch_menu`／`arch_reboot` → 選んだゲームが起動する。ログに `PF b4 rst goto skip after gd`。
  - そのゲームの中でリセット（8 s より後）→ GDmenu に戻る。
  - START →「BIOS メニューへ」（`52 82` なし）→ 今までどおり GDmenu（直していない）。
  - 引き渡しで DC_RSTn が 2 回、別々の `health` に分かれて落ちると、2 回目で GDmenu に戻る。ログの `PF b4 rstn n=` の数で確かめる。

### R243 HW session 2026-12-06：R238 のパイプラインの PUT・netgd-menu の起動（ハンドオフで GDmenu に戻る）（ユーザー、Opus が記録）

- 番号について：初めは R242 で書いたが、`fix/rst-grace` の R242（reset の猶予）が先に `build/netgd-b4` に入ったので R243 に振り直した。
- 記録：Opus（ブランチ `prep/hw-next`、worktree `H:\OpenGDEmu-hwprep`）。実機の作業はユーザー。この項の記録のときは実機・dcload・probe に触れていない。
- **R238 パイプラインの netgd-mgr**（`H:\netgd-test\hwkit\mgr-pipe\`、cdi sha256 `8bd49280…`）：
  - `install-mgr` で SD のフォルダ **180**（GDmenu の **#33**）に入れた（Dreamcast で A）。
  - PUT 2 MiB：**3.5 s = 592 KiB/s**（旧 netgd-mgr 422 KiB/s）。
  - PUT 512 MiB（`big-512MiB.bin`、crc32 50C4453B）：**643.2 s = 815 KiB/s**（旧 netgd-mgr 496、R231 の後 534 → **+53%**）。
  - DC 側の `verify --crc32`：2 本とも OK（2 本で 236 s）。
  - `/NGHWTEST`（`PIPEBIG.BIN`・`PIPE2M.BIN`）はカードに残したまま（次の座り作業で、ユーザーの了承のあとに消す）。
  - R241 の心配（深さ 2 で窓いっぱい → 422 のやり直し）が速さを落とした様子はない。`--put-inflight 1` との比べ（R238 の手順 5）はしていない。
- **netgd-menu（R240 のビルド、dcload-ip から）**：
  - 一覧は OK。CRAZY TAXI（フォルダ 16、位置 15）を選ぶ → **GDmenu が開いた**（ゲームが起動しない）。
  - START →「Go to the BIOS menu」（起動の要求なし）→ GDmenu が自動で起動した。
  - Info → ハンドオフを「restart the console」（`arch_reboot`）にして CRAZY TAXI → やはり GDmenu。
  - 結論：**KOS のどのハンドオフでも DC_RSTn が落ち**、b4 の RESET_GOTO（`GDEMU.ini` の `reset_goto=1`）がフォルダ 01 をマウントし直す。`52 82 n` の位置の数え方（R237・R240）のせいではない（位置を送っていない START の道でも同じ）。
  - 仮説（調べのメモ `handoff-notes.md`）：GDmenu のブートローダーがシステムコールのベクタ（In-Game Reset）をつなぎ替え、GDmenu から起動した dcload-ip がそれを引き継ぐ。KOS の `arch_menu` → `syscall_system_bios_menu()` → GDmenu のフック → ハードのリセット → DC_RSTn。R208（GDmenu から起動したゲームの ABXY+Start で DC_RSTn）と合う。
  - 直し：R242（`fix/rst-grace`、7b478cbb で `build/netgd-b4` に入った）。ホストの `52 82` のあと 8 s の中の**最初の** DC_RSTn では reset_goto をしない。START の道（`52 82` なし）は直していない（今までどおり GDmenu）。試験用の OGF：`H:\netgd-test\hwkit\fw\NETGD-rstgrace.OGF`（sha256 `553a6017…`）。
- しなかったこと：R239 の CMD18 の A/B（`fw-cmd18` の 3 本）、GUI の新しい機能（GDmenu # 列・VMU のアイコン・番号の整理・ファームの更新）の実機の確認。
- 次の座り作業：手順書 `docs/research/hw-session-next.md`、PC 側のスクリプト `tools/netgd/hwtest/hw-session-next.ps1`（rstgrace の書き込み → netgd-menu の起動とリセット → GUI → CMD18 の A/B → 最後のファームの選択）。
- 準備で足したもの（`prep/hw-next`）：`hwkit_util.py` の `positions`（ファームと同じ数え方で GDmenu の位置の表、`--save` でカードの一覧）と `diffsnap`（2 つの一覧を比べ、許したフォルダの外の変化で exit 1：GUI の番号の整理の試験の守り）、試験 `tests/test_hwkit_util.py`（4 件）。GUI のファームの更新に要る汎用の `netgd-ogfput.elf`（`/pc/NETGD.OGF` を読む）をビルドしてキットの `ogfput\` に置いた（sha256 `d649f345…`）。GUI の番号の整理は 900 以上の試験用フォルダ（イメージなし）だけで行い、「詰める」はプレビューだけと決めた。
- Sonnet のレビュー（7db098c3）を受けて直したこと：スクリプトの変数 `$fw`（局所）が表 `$Fw` を隠していた（PowerShell の名前は大小を区別しない）→ F で書けない・カードのファームが unknown になるところだった。表を `$FwKit` に、局所を `$cardfw` に。状態のファイルを P0 ごとのフォルダに分け、G0 はカードの一覧を自分で読み直して守りを決める、G4 は中身が `NGRNTEST.TXT` だけのときだけ消す、書く前に OGF の sha256 を期待の値と比べる、C の途中で止めたときは注入ビルドが残る（R で戻す）と表示。
- 関連：R237・R238・R239・R240・R241・R242、`docs/research/hw-session-2026-12.md`。

### R244 HW 2026-12-08：ゲーム中の CD-DA（ChuChu Rocket、Redump の cue/bin）（ユーザー、Opus が記録）

- 目的：README の「ゲーム中の CD 音声・繰り返しは耳での確認が残る」を片付ける。カードの一覧（`hwkit_util.py scan`）では、高密度域に音声トラックを持つ市販のゲームが無かった（Crazy Taxi・MvC2 は持たない）。
- イメージ：ユーザー自身のダンプの ChuChu Rocket!（USA）の Redump の cue/bin。19 トラック（高密度域はトラック 3 がデータ、**4〜18 の 15 本が音声**、19 がデータ）、ファイル 19 本、1.1 GiB。変換なし。
- 転送：`netgd send <cue> --slot 18`（経路 http、R238 のパイプラインの netgd-mgr、フォルダ 180）。21 ファイル、照合と確定まで 2,226 s（途中で Dreamcast の A の確認を待った時間を含む）。`netgd end` のあとリセット。
- ファーム：カードの製品（b8i-v7n の形、R236 の既定）。R242 の rstgrace はまだ書いていない。
- 結果（耳での確認、すべて OK）：タイトルの曲、曲の頭の欠け・ずれなし、メニュー → ゲームで曲の切り替え、曲の終わりからのループ、ステージの読み込みで音の止まり・ノイズなし、数分遊んで止まりなし。
- これで README の CD 音声の行の「ゲーム中」「繰り返し」は確認済みにした。cue/bin を直接置いたゲームの起動の確認も 2 本目（R226 の Crazy Taxi に続いて）。
- 関連：R201・R203（CD-DA の形式・v55r）、R222・R226・R230（cue/bin）、R238。

### R245 HW session 2026-12-08・09：rstgrace（R242）の書き込み、netgd-menu の起動とリセット、GUI の実機の確認（ユーザー、Opus が記録）

- 手順：`tools/netgd/hwtest/hw-session-next.ps1`（12-08 は P0・F・M、12-09 は P0・G0〜G5）。記録は `H:\netgd-test\hwkit\session-next\20261208-231402\` と `20261209-211523\`（ローカルだけ）。GDmenu の位置は CRAZY TAXI（フォルダ 16）= 15、cue のフォルダ 179 = 33、netgd-mgr（フォルダ 180）= **34**（12-08 にフォルダ 18 を足したため、R244）。
- **F（12-08）**：dcload-ip から `netgd-ogfput-rstgrace.elf` で rstgrace（`NETGD-rstgrace.OGF`、sha256 `553a6017…`）を書いた →「Installed」。電源の入れ直しのあと、カードの `NETGD.OGF` = rstgrace、ファームの文字列 `netgd-b4 ogfw`。書く前のカードは b8i-v7n（sha256 `b2276f84…`）。
- **M（12-08、netgd-menu は dcload-ip から）**：
  - M1：netgd-menu → CRAZY TAXI（フォルダ 16）→ **ゲームが起動した**（SEGA のロゴ → タイトル、29.2 s）。R243 の「GDmenu に戻る」は **R242 で直った**。
  - M2：netgd-menu → cue のフォルダ 179 → ゲームのタイトル画面（46.3 s）。
  - M3：netgd-menu で起動したゲームの中で、12 s 後のリセット → GDmenu（期待どおり：猶予の 8 s の外）。
  - M4：GDmenu → CRAZY TAXI（11.9 s）→ 12 s 後のリセット → GDmenu（今までの動きは変わらない）。
  - M5（猶予の中のリセット 2 回）：途中でユーザーが電源を切ったので**判定なし**（記録は first=other・second=other）。次の機会にやり直す。
  - M6・M7（START →「Go back to the BIOS menu」）はしなかった。
  - 気づき：netgd-menu からの起動（29.2 s）は GDmenu からの起動（11.9 s）より遅い。ハンドオフ（BIOS の経由）の時間と思われるが、まだ調べていない。
- **G（12-09、GUI、ファームは rstgrace）**：
  - G0：試験用のフォルダ 900・905（`NGRNTEST.TXT` だけ）を作った。イメージがないので、どちらも GDmenu の位置は skip。
  - G1：GUI の「GDmenu #」の列が `positions` の表と一致（CRAZY TAXI 15、フォルダ 180 = 34、900・905 = スキップ）。
  - G2：VMU の欄（A1、14 件）：アイコン・名前・ブロック・説明がすべて出た。「?」のアイコンは VMS の見出しを持たない 1 件だけ（ゲームのセーブではないファイル。期待どおり）。読むだけ。
  - G3：「番号の整理」：「詰める」はプレビューだけで「やり直す」。905 → 903（「番号を指定」）と 900 ↔ 903（「下へ」）を実行。確認の画面は期待の名前の変更だけ、目印のファイルは /900 = B・/903 = A（期待どおり）、`diffsnap` で試験用のフォルダの外の変化 0。
  - G4：ユーザーが DELETE と入力した後に、GUI で `/NGHWTEST`（R243 の試験データ、512 MiB + 2 MiB）を削除、スクリプトが 900・903 を削除。カードは P0 と比べて、この 2 つ以外は同じ。
  - G5：GUI の「ファームウェア更新」に同じ rstgrace の OGF と汎用の `netgd-ogfput.elf` → dcload-ip で「The drive already runs this firmware. Nothing to do.」（何も書かない）。GUI はその後も問題なく、普通に閉じた。
- まだしていないこと：M5 のやり直し、C（R239 の CMD18 の A/B）、Z（最後のファームの選択）。カードは rstgrace のまま。
- 関連：R239・R240・R242・R243・R244、`docs/research/hw-session-next.md`。

### R246 読みの速さの見直し：v7n はもう純正並み、2352 B のトラックはチャンクごとに CMD18 が 2 本（Opus、記録とコードの分析）

- 問い（ユーザー）：README の「純正の約 7〜9 割」を改善できるか。
- 分かったこと 1：「7〜9 割」は b7v6（12-03）の数字のままだった。R226 の DIAG の記録（`OpenGDEmu-b4/tools/pinfind/out/b8rd7n-ct-rtt.txt`、b8rd7n、24 MHz、Crazy Taxi）では、v7n の大きな読み（32 セクタ以上で速いもの 272 本）は 1 チャンク（8,160 B）**2.41 ms**（SD 1.70・押し込み 0.62・待ち 0.07）、32 セクタの読みの中央値 **21.5 ms（約 2,970 KiB/s）**。`PF b4 tp` の平均は約 2,202 KiB/s（記録の中で 2,176〜2,266、純正の 2,279 の約 97〜99 %、測り方は違う）。README と `docs/guide/usage.md` を「純正とほぼ同じ」に直した。
- 分かったこと 2：この Crazy Taxi のデータのトラック（track03）は **2352 B のセクタ**（Redump の形）。`PF b4 sdt` の数は電源投入からの累計なので最後の行で見る：c18=5,548・blk=55,991 → CMD18 1 本あたり 10.1 ブロック・828 µs（線の上は 1 ブロック 42.7 µs、残り約 0.4 ms が 1 本ごとの固定費）。
- 原因（コード）：チャンク 4,080 語は 4 セクタに少し足りず、窓 5 セクタ（`WIN_SECTORS`）のうち重なる 1 セクタを残して（`b4_card.rs` の `win_load`）、新しい 4 セクタをスロット 1〜4（16 ブロック）に読む。
  - 2048 B のトラック：1 チャンク 1 本（16 ブロック）。32 セクタの読みは CMD18 8 本・128 ブロック、読み直しなし。
  - 2352 B / 2336 B のトラック：`gather_sectors` の raw の道（`b7.rs`）は 16 ブロックの空きに 3 セクタしか入らない（`raw_fit`、`tests/b7.rs` の既存の試験でも 16 → 3・20 → 4）ので、4 セクタ目はスクラッチ経由の 2 本目になる。32 セクタの読みは CMD18 15 本・約 153 ブロック（模型、実機の 10.1 ブロック / 本・2.12 セクタ / 本と一致）。
- 改善案 A（小さい、RAM +0、フラッシュ約 150〜250 B）：2352 / 2336 B のときだけ、スロット 0 をスクラッチ（2,560 B、raw の道では空き）に退避して窓全体（20 ブロック）に 1 本で 4 セクタを読み、後ろから各セクタの中身を正しいスロットへ移し、スロット 0 を戻す。32 セクタの読みが CMD18 8 本になり、1 チャンク約 0.42 ms 短く（見込み 2,950 → 約 3,400 KiB/s、2352 B のトラックだけ）。失敗のとき窓は空になり、今の `win_load_rec`・SD18_OFF・CMD17 の道はそのまま。CD_READ の変種（`var_load`）は通らない。
- 見送り：窓を 6 セクタにする（+2,048 B の RAM、SRAM1 の空きは 472 B）、押し込みと SD を重ねる案 C（窓 2 面で +8〜10 KiB、RAM が足りない）。
- 確かめ方：ホストの試験（`common/psload/tests/b7.rs`・`b7_frag.rs`）で 2352 / 2336 B・各オフセット・断片化のカードで今の道とバイト単位で同じ、32 セクタで CMD18 8 本。実機は DIAG の b8rd7n で Crazy Taxi と MvC2：`sdt` の blk/c18 が約 10 → 約 19、`rt` の cnt=32 の sd が約 15 → 約 12 ms、fallback 0。
- 関連：R223・R225・R226・R236。

### R248 CCD・MDS・ISO を PC で変換して送る（`netgd send`・`netgd convert`・GUI・MCP、ファームの変更なし）（Opus）

- 問い：Dreamcast の CD-R / MIL-CD の自作ソフトに多い CCD（CloneCD）・MDS（Alcohol 120%）と ISO を、ファームを変えずに扱えるか。
- 結論：PC の側で、ファームが今読める形に変換してから送る。**カードに `.ccd` / `.mds` / `.iso` をそのまま置いても読まない**（今までどおり）。ブランチ `feat/img-convert`（main e0180a5d から）、実機は未確認。
- 形（`tools/netgd/netgd/imgconv.py`）：
  - CCD（`.ccd` + `.img`、`.sub` は使わない）・MDS（版 1.x、`.mdf` は 2,352 B か、サブチャンネル付きの 2,448 B → 2,352 B に落とす）→ **CDI**。トラックは元の LBA のまま（2 つ目のセッションのデータは 1 つ目の終わり + 11,400 = リードアウト 6,750 + リードイン 4,500 + プリギャップ 150、`tools/mksdcard/mksdcard.py` の定数と同じ）。音声・Mode 1 は 2,352 B、**Mode 2 は 2,336 B**（同期と見出しを外す）。理由：ファームは 2,352 B のデータのセクタの中身を常に 16 バイト目から出す（`mcu/netgd/src/gdi.rs` の `user_data_offset`、`ide.rs` の `2352 => &sector_buf[16..]`）ので、生の Mode 2 を 2,352 B のまま入れると 8 バイトずれる。各セッションの最初のトラックの前にプリギャップ 150（詰め物）、ほかはプリギャップ 0（`cdi.rs` は LBA = start_lba + pregap − 150 なので位置は変わらない）。
  - `.img` の中の置き方：セッションは間を空けずに続く。次のセッションの最初のプリギャップが入っているかは書かれていないので、`.img` の大きさに合う置き方（なし・`INDEX 0`・150）を試し、**データトラックの最初のセクタの同期と MSF** で決める。合わなければ断る。MDS は 2 番目以降のトラックのプリギャップが `start_offset` の前にある形（libmirage の読み方）を先に試し、同じく見出しで確かめる（ほかの実装は形式を知るために読んだだけで、コードは写していない）。
  - ISO：PVD（セクタ 16）で置き場所の LBA を決める。mkisofs `-C a,b` は LBA 0 からの大きさを書くので「ボリュームの大きさ − ファイルのセクタ数」が候補だが、ボリュームの後ろの詰め物（cdrtools は 150 セクタ、大きさに数えない）があるとずれる（Sonnet のレビューで指摘：150 の詰め物の 45,000 の ISO が 44,850 の MIL と誤って判定された）。そこで候補（それ、それ + 150、0、45,000、11,702）ごとに、PVD の示す根のディレクトリの位置に自分を指す「.」の記録（ディレクトリの印つき）があるかを確かめ、ちょうど 1 つ合ったものを使う。無い・2 つ以上なら断る。**45,000** → GD の cue の組（`track01.bin` = LBA 0 の 0 だけの Mode 1 の 300 セクタ（EDC・ECC 付き）、`track02.raw` = 150 + 302 セクタの無音（LBA 450、いつもの自作の GDI と同じ）、`REM HIGH-DENSITY AREA`、`track03.iso` = ISO そのまま `MODE1/2048`）を cue のイメージ・ジョブ（R230）で。**11,702〜44,999** → CDI（1 つ目のセッションに無音の音声 1 本 = LBA − 11,400 セクタ、2 つ目に ISO を Mode 2 Form 1、mkdcdisc の 2 セクタのポストギャップ）。それ以外（0 = 普通の ISO）は断る。推測はしない。
  - 前提：BIOS が読む IP.BIN は起動のトラック（GD は LBA 45000 のトラック、MIL-CD は最後のセッションの最初のトラック）の最初のセクタ。track01 の中身は BIOS の起動には使わない前提で 0 にした（mksdcard・自作の GDI と同じ考え。実機で確かめる）。起動のトラックに `SEGA SEGAKATANA` が無いイメージは断る。
- CDI の書き方：`tools/mksdcard/mksdcard.py` の `build_cdi` と EDC・ECC・セクタの形を `tools/netgd-send/netgd_send/cdiwrite.py` に移した（netgd の exe にも入る）。トラックごとに LBA を指定できるようにした。mksdcard の出力は**変わらない**（`--small` のカード・variants・cdvar の全 36 ファイルの md5 が移す前と同じ）。EDC は 2,056 / 2,064 / 2,332 B のときパリティのマスク（`int.bit_count`）で計算して約 8 倍速く（1 セクタ 395 → 48 µs、Form 1 の 1 セクタ 522 → 190 µs）。
- 送り方（`ops.plan_image`）：変換したものを `.cdi`（システムの一時フォルダ `netgd-conv-*` の `disc.cdi`）または cue の組として今までの道で送る（`NETGD.MF`・再開・`verify` はそのまま）。変換は毎回同じバイトなので、止まっても同じコマンドで続きから（変換はやり直す）。送り終わると一時フォルダを消す（終了時にも）。`netgd convert IN OUTDIR` は Dreamcast なしで同じ変換を OUTDIR に書く（カードリーダーの人向け）。GUI はドロップと「送る」の選択に `.ccd/.mds/.iso`、確認の文に変換の注意（日英）。MCP の `sd_send_image` は `.img` / `.mdf` も `NETGD_MCP_ROOTS` の中かを先に確かめ、一時の CDI は確かめの対象にしない。
- 試験（すべて合成のデータ）：`tools/netgd/tests/test_imgconv.py` 18 件（レビューの後 23 件）。mksdcard の CDI（音声 302 + Mode 2 Form 1 400）と同じ中身の CCD（プリギャップの有無）・MDS（2,352 / 2,448 B、プリギャップの有無）から作った CDI が **mksdcard の CDI とバイト単位で同じ**。`cdi.rs` の読みの写しと、`common/discimg` の `cargo run --example inspect`（ファームの解析そのもの）で表が一致。GD の ISO は `cue.py`（`cue.rs` の写し）で track 3 = LBA 45000・2,048 B、MIL の ISO は mksdcard の CDI と表・記述子が同じ。断る形（`.img` の不足・余り・端数、スクランブル、MDS 版 2、2,448 B で印なし・印ありで 2,352 B、`.mdf` の不足、普通の ISO、IP.BIN なし、合わない PVD）、偽の DC での送信・途中で止めて再開・一時フォルダが空になる・CLI・MCP（ルートの外の `.img`）。netgd の全試験 493 件 OK（`test_mcp_tools` の「不正な拡張子」の例を `.iso` から `.nrg` に）、mksdcard・fragcopy・cdvar・netgd-send・gdprobe・netgd-expect の試験 OK。
- レビューの後の直し（Sonnet のレビュー、同じ R248）：ISO の LBA を根のディレクトリで確かめる（上）。`.mds` の名前の欄の `*` で始まる名前もフォルダの外を指せないようにした（`*\..\..\evil.bin` を断る）。`.ccd` の `Session=01` のような先頭の 0 を読む。MIL の下限を 11,400 + 302 = 11,702 に（`CDDA_MIN`・mkdcdisc と同じ）。`convert` は入力を確かめてから出力のフォルダを作り、GD の cue の組も `.part` に書いてから名前を変える（止まっても `.part` は残さず、`disc.cue` は最後）。試験は 23 件。
- 制限：2,048 B の MDS、複数の `.mdf`、MDS 版 2（`.mdx`）、スクランブルの CloneCD、DVD は断る。1 つのセッションに音声が何本もある MDS では、2 本目からの音声トラックの位置はデータの見出しで確かめられない（`start_offset` の前にプリギャップがある形として読む）。CD-TEXT・サブチャンネル（`.sub`）は捨てる。ISO を CDI にするたびに EDC・ECC を計算する（600 MB で約 1 分）。
- 実機で確かめること：(1) MIL-CD の CCD か MDS（自作ソフト、音声 + データの 2 セッション）を `netgd send` → GDmenu から起動。(2) GD の形の ISO（`-C 0,45000` の自作）を `netgd send` → 起動。(3) MIL の ISO → 起動。(4) `netgd convert` の結果をカードリーダーで置いて起動。(5) 送信を途中で止めて同じコマンドで再開。
- 関連：R137・R224（mksdcard の CDI）、R222・R228・R230（cue）、`tools/netgd/README_ja.md` の「CCD・MDS・ISO」、`docs/guide/usage.md`・`pc-software.md`。

### R249

- 日付：2026-12-10。担当：Fable（調査、読むだけ。ユーザーの指定）。問い：SD の 01〜03（GDmenu、dcload-ip、netgd-mgr）を 1 つにできるか。GDmenu はオープンソースか。
- 結論：GDmenu はソースもライセンス文も公開されていない（二次資料と手元の v0.6 の readme）。openMenu（修正 BSD、github.com/mrneo240/openmenu）はあるが、一覧は PC のツールが焼き込み、出所の書かれていないブロブがある。土台は `tools/netgd-menu` にする。
- 段階：1) 01 は GDmenu のまま 02・03 を 1 枚にまとめる。2) 実機で固まったら netgd-menu を 01 にし GDmenu を退避（未決定）。
- 信頼度：二次資料（外部の事実）／推測（段階 2 の見込み）。Opus の検証：実装で arch_exec の経路を確認（R250）。

### R250

- 日付：2026-12-10。担当：Opus（実装）、Sonnet（`e6cf06fe` の読むだけレビュー）。問い：段階 1 の実装。
- 結論：`feat/menu-tools` の `e6cf06fe`・`dbf74c0a`。X の Tools メニュー（Information／SD / VMU Manager／dcload-ip／Back）から `arch_exec`。SD の `/NETGD/TOOLS/*.BIN` があれば優先、無ければ組み込み。ディスクの名前は「DC TOOLBOX」（ユーザー決定）。dcload-ip は 2.0.3（DreamSDK、`a78576c`）で、dc-bba-tools の `loader.bin` と同じバイト列。
- レビュー：重大・中の指摘なし。軽微 2 件（起動拒否後に NOSD が上書きされる、`tools_bins.sh` の古い生成物）は `dbf74c0a` で修正。修正分の再レビューはしていない。
- 試験（Opus の報告）：netgd-menu ホスト 145 件 OK、netgd-mgr ホスト OK、KOS ビルド警告 0。
- 成果物：`tools/netgd-menu/DC-Toolbox.cdi`、sha256 `42c39effd0cd535cb9bf66c6fe6bdc2e3b4dded9eeea1d67e7263c436996ad80`。
- 信頼度：確認済み（コードとホスト試験）。**実機では未確認**。手順は `docs/research/hw-tools-disc.md`。

### R251

- 日付：2026-12-10。担当：ユーザー（実機）と Sonnet（PC 側）。問い：DC TOOLBOX（R250、`dbf74c0a`、SD フォルダ 07）は実機で動くか。
- 結論：07 の DC TOOLBOX → SD / VMU Manager が起動（ユーザー）。PC から ping、arm、`/` の一覧が通り、`/07` は保護対象（`guard.self` は `/03`、`self_folders` は `/03` と `/07`）。書き込みなし。
- 07 の DC TOOLBOX → dcload-ip が起動（ユーザー）。`dc_auto.ps1 -Preset hello_bba -NoBuild` で送信・実行でき、コンソール、dcload type 1、`/pc/` の読みが通った。
- 注意：送信の前に、netgd MCP が残した `dc-tool-ip`（netgd-mgr.elf を送ったもの）をユーザーの了承で終了した。
- 未確認：SD の `/NETGD/TOOLS/*.BIN` 版の起動（T5）、SD への書き込み、一覧からのゲーム起動。
- 信頼度：確認済み（実機）。

### R252

- 日付：2026-12-11。担当：Sonnet。問い：ユーザーの指摘（DC TOOLBOX から開いた画面が netgd-mgr の名前のまま）。
- 結論：TV の表示名を `MGR_TITLE`（"DC Toolbox - SD / VMU Manager"）に変更。API の id（`MGR_APP` = "netgd-mgr"）は PC のツールが確かめるので変えない。単体の netgd-mgr.cdi も次に作ると同じ表示になる。
- 試験：netgd-mgr ホスト（HTTP 33 件 OK）、KOS の警告 0。`DC-Toolbox.cdi` sha256 `22ad90611966b8ea24538a584d04dfdc7ad80715a77ea3e7553e5b4565070353`。
- 信頼度：ビルドと試験は確認済み。実機の表示は未確認。

### R253

- 日付：2026-12-11。担当：Sonnet。問い：`feat/menu-tools` を main に入れてよいか（ユーザーがマージを指示。push は指示なし）。
- 結論：ローカル CI（`0ac74057`）は OK=45、FAIL=1。失敗は `test-gdprobe-host` で、`tools/ci-local/run.sh` が作業用の写しに `tools/netgd-send` を入れないため（R248 で `mksdcard.py` が `netgd_send` を読むようになった。このブランチは該当ファイルを変えていない）。写しに足して同じ試験を回すと 29 件 OK（skip 2）。main に fast-forward でマージ、push はしていない。
- 残り：`run.sh` の写しの対象に `tools/netgd-send` を足す。SD / VMU Manager から DC Toolbox のメニューへパッドで戻る機能（ユーザー依頼、次の更新）。
- 信頼度：確認済み。

### R254

- 日付：2026-12-11。担当：Opus（実装）、Sonnet（レビュー）、Fable（再デバッグと公開前監査、ユーザーの指定）。問い：SD / VMU Manager から DC Toolbox のメニューへパッドで戻る（`feat/mgr-back`）。
- 実装：Y だけを 1 秒（`src/mgr_back.c`）。SD の鍵 → ARM（読むだけ）→ `NETGD-MGR.TAG` で題名が DC TOOLBOX のフォルダがちょうど 1 つ → `nm_fw_position` → セッション終了 → `52 82 n` → `arch_menu`。SD に書いた後・ジョブ中・質問中・VMU 書き込み中・dcload の下では断る。あわせて `tools/ci-local/run.sh` の写しに `tools/netgd-send` を追加。
- Sonnet の指摘（中 1：全部許可中の VMU 書き込みを再起動で切る。低 2：押しっぱなしの Y、失敗後の session ended。表示 1）は `1f0fe7af` で修正。
- Fable の結論：push 可。高なし、Sonnet 指摘の 3 件は閉じている。公開監査で新たな問題なし（バイナリ・秘密・個人情報なし）。
- 残り（直していない）：
  - 中（機能のみ）：`arch_menu` は BBA・KOS のネット・他のスレッドが動いたまま呼ぶ。R245 の実機の道とは条件が違う。T6 で失敗したら `irq_disable()` を前に置く案。
  - 低：タグ付きフォルダが `MGR_SELF_MAX` 超だと「ちょうど 1 つ」が保証されない／鍵待ちと ARM の間は UI が止まり、PC は 503／「Y だけ」は A・B・X・Y・START の中の判定／純正 GDEMU の単体起動でもパッドだけで E0 が出る／DISARM 後の INFO 失敗を見ずに `52 82`／`tools_kos.c:4` の「実機未実行」が古い／単体 netgd-mgr.cdi からも Toolbox へ戻る。
- 試験（Opus の報告）：netgd-mgr unit 537・store 27・HTTP 44（skip 1）、netgd-menu 145、KOS 警告 0。
- 信頼度：コードとホスト試験は確認済み。**「戻る」は実機で未確認**（手順 T6）。

### R255

- 日付：2026-12-11。担当：Opus（実装）、Fable（差分の再確認）。問い：R254 の残り（`arch_menu` を網・スレッドが動いたまま呼ぶ）の改善（ユーザーの指示）。
- 実装（`a30dd5f4`）：HTTP を静かにする（3 秒）→ 失敗しうる手順 → `nm_net_shutdown` → `52 82` → `irq_disable` と maple DMA の待ち → `arch_menu`。`52 82` が断られた後は「press RESET」を出す。
- Fable：push 可。高・中なし。低：`/api/events` などの長い待ちが `http_hold` を見ない（pcbusy で断ることがある）／`nm_net_shutdown` が戻らなければ表示が止まる（RESET で復帰）／Y のたびに keep-alive が切れる／網が上がらなかった画面では `net_shutdown` を呼ばない。
- 試験（Opus の報告）：netgd-mgr unit 539・store 27・HTTP 45（skip 1）、KOS 警告 0。
- 信頼度：コードとホスト試験は確認済み。**実機では未確認**（T6）。

### R256

- 日付：2026-12-11。担当：ユーザー（実機）。問い：SD / VMU Manager の「戻る」（R254・R255）は実機で動くか。
- 結論：SD フォルダ 02 の DC TOOLBOX（sha256 `fe79c941…`）→ SD / VMU Manager → Y を 1 秒 → DC TOOLBOX のゲーム一覧が出た（T6a）。
- 未確認：T6b（PC が読んだ後）、T6c（SD に書いた後の拒否）、T6d（dcload の下）、かかる秒数。
- 信頼度：確認済み（実機、ユーザーの報告）。

### R257

- 日付：2026-12-11。担当：Opus（計画、読むだけ。ユーザーの指定）。問い：次の段階（Toolbox を 01 にして GDmenu を外す）をどう進めるか。
- 結論：いきなり 01 を入れ替えない。引き渡しは GDmenu のベクタのフックに依存し（R242・R243・R245）、外すとゲーム中リセットでの復帰（R208）・地域と VGA のパッチ・速い起動・自動起動を失う見込み。
- 推奨 2a：`reset_goto` を Toolbox のフォルダにし GDmenu は 01 に予備で残す。順番：段階 0（T6b〜d・T5、R254・R255 の低。まず純正で E0 が出る件）→ 段階 1（起動時間の動画 4 本、GDmenu を通らない `arch_menu`/`arch_reboot`、IGR）→ 段階 2（2a の実装）→ 段階 3（01 へ移す、任意）。
- 29.2 s と 11.9 s の差は BIOS の起動手順が主因という見立て（推測、未測定）。
- 信頼度：コードと LOG の事実と推測を分けた計画。実機は未実施。Opus。ユーザーの判断は未了。

### R258

- 日付：2026-12-11。担当：ユーザー（実機）、Sonnet（PC 側）。問い：「戻る」の T6b・T6c（`DC-Toolbox.cdi` `fe79c941…`）。
- 結論：T6c 合格（SD に `/NGTOOLS.TXT` 17 B を書いた後は Y で戻らず表示が出た）。T6b 合格（再起動後、PC が `/` を読んだ後に Y で一覧に戻った）。T6d は未実施。
- 信頼度：確認済み（実機、ユーザーの報告）。

### R259

- 日付：2026-12-12。担当：Opus（実装）、Sonnet（レビュー）、Fable（デバッグ、ユーザーの指定）。問い：段階 0（R254・R255 の低の修正、`fix/toolbox-stage0`）。
- 実装（`d327632f7`・`f11b387fd`・`371fa8ac6`）：純正 GDEMU には `52 00` だけ（戻ると ARM の関門）／DISARM 後の INFO 失敗は断る／印のフォルダ 32 超は断る／長い待ちが `http_hold` を見る／古い注釈。網が上がらない場合の `net_shutdown` は危険なしと確認して文書化。
- Sonnet：高 1（PC の ARM が純正に E0 を送る）、低 1 → `371fa8ac6` で修正。
- Fable：実機に入れてよい、push 可。高なし。試験は netgd-mgr unit 552・store 27・HTTP 50（skip 3）、t2 46、netgd-menu 142 中 error 1（作業用コピーに `common/psload` が無いためと見ている）。
- 残り：中 1（`52 00` が無応答のとき `fw_xfer_recover` と再送をしない。DRQ が残ると Dreamcast のリセットまで ARM できない）。低 5（OTHER を聞き直さない／503 に step が無い・PC の文言／無応答時の案内行／`s_bus_arm` の診断値／`docs/design/netgd-manager.md:211` が古い）。
- 成果物：`DC-Toolbox.cdi` sha256 `f87d28d843ae773e644e78ded7f5e77d4fc2b7cac224ae9f3e8f1d678c452189`。**実機では未確認**。

### R260

- 日付：2026-12-12。担当：Opus（実装）、Sonnet（レビュー）。問い：R259 の中（`52 00` が無応答のとき立て直さない）。
- 実装（`a9c8a119e`）：`mgr_gdemu_probe` が G1 の保護を確かめ、無応答なら `fw_xfer_recover(2000)` の後に `52 00` を 1 回だけ送り直す。
- Sonnet：実機に入れてよい。低 3（最悪時間が約 3 秒から約 8 秒／無応答が続く場合などの試験が無い／再送のログが無い）は直していない。
- 成果物：`DC-Toolbox.cdi` sha256 `3529c7045582d8b8a6879c87f8ee5cbb6b8658f05f35fbd494cad32a32bcb978`。**実機では未確認**。

### R261

- 日付：2026-12-12。担当：ユーザー（実機）、Sonnet（PC 側）。問い：段階 0 の `DC-Toolbox.cdi`（`3529c704…`）は実機で動くか、T6d。
- 結論：新しいディスクで Toolbox → Manager → Y で一覧に戻った（単体起動）。T6d 合格：Toolbox → dcload-ip → `netgd start --elf`（段階 0 の ELF）で `mode=dcload`、最初の ARM で NetGD と判定（`firmware.netgd=true`、SD の一覧が通る）、Y では戻らず、`netgd end --exit` で `dc-tool-ip` が終了（SD への書き込みなし）。
- 未確認：T5（`/NETGD/TOOLS` 版）、純正 GDEMU での動き。
- 信頼度：確認済み（実機）。

### R262

- 日付：2026-12-12。担当：Fable（デバッグ、ユーザーの指定）。問い：main（`bb9c5db67`）の DC Toolbox 全体（`3bf1c6bb..`）に不具合があるか。
- 結論：高・中なし。新規の低 5：N1 カードの古い `/NETGD/TOOLS/NGMGR.BIN` が組み込みより黙って優先（`nm_tools.c:53`）／N2 `DCLOAD_IP` が netgd-mgr の `NET_IP` に渡らない（`tools_bins.sh:42`）／N3 PC 側が `leaving` を知らず `no_sdw` の文が合わない（`msg.py`）／N4 BBA で `install-mgr` すると DC TOOLBOX が 2 つになり「戻る」が断る／N5 注釈と `.new` の残り。
- 通っていない実機の経路：T5（カード版）、Y:Network の後の Tools 起動、純正 GDEMU。
- 今直す候補：PC の文言（N3）、N2、`docs/design/netgd-manager.md:211`、N1 の表示。
- 試験（Fable の実行）：netgd-menu 145 件、netgd-mgr unit 552・store 27・HTTP 51（skip 3）。
- 信頼度：コードの読みとホスト試験。直していない。

### R263

- 日付：2026-12-12。担当：Opus（実装）、Sonnet（レビュー）。問い：R262 の低 4 件の修正（`fix/toolbox-polish`）。
- 実装（`f88043cb0`・`44f96f089`・`7267c8945`）：PC の `leaving`／`no_sdw` の文（DC の message を先に）／`tools_bins.sh` が netgd-mgr にも IP を渡し専用の空の build dir で作る／設計書 §5.2 の `52 00` の関門／Tools の行の `SD card (differs)`（大きさだけの比較）。
- Sonnet：直すべき不具合なし。実機に入れてよい、push 可。
- 試験（Opus）：netgd PC 504（skip 1）、netgd-menu 146、KOS 警告 0。
- 成果物：`DC-Toolbox.cdi` sha256 `b268679e38dc06d78c8f8d5f6a7977ec149ddf3656237f071ead3f5b7b8e7e5f`。**実機では未確認**。

### R264

- 日付：2026-12-12。担当：ユーザー（実機）。問い：R263 の `DC-Toolbox.cdi`（`b268679e…`）は実機で起動するか。
- 結論：SD フォルダ 02 の DC TOOLBOX が起動し、Tools メニューが出た。「differs」の表示は未確認（カードに `/NETGD/TOOLS` 版が無い）。ローカル CI は OK=46、FAIL=0。
- 信頼度：確認済み（実機、ユーザーの報告）。

### R265

- 日付：2026-12-12。担当：Sonnet。問い：操作ガイド（画面写真つき）を公開リポジトリに載せるには。
- 結論：`docs/manual/`（`index.html`、`img/` の PNG 14 枚、`parts/` と `parts/assemble.py`）に置き、ルートの `README.md` からリンクした。画像は base64 の埋め込みをやめて相対参照。
- 公開向けの直し：作業 PC 固有のパス（exe・作業用 worktree・ツール類）をリポジトリ相対か例のパスにし、exe・`netgd-mgr.elf`・`netgd-ogfput.elf`・DC Toolbox はビルド手順にした。画面写真が架空のデータであることを本文に書いた。
- 画像の確認：14 枚を目視。市販ゲームの絵・名前、個人情報、ユーザーのパスなし。PNG に文字のメタデータなし。
- 信頼度：手順はリポジトリの Makefile・スクリプト・README の読みに基づく。今回ビルドと実機の実行はしていない（`assemble.py` だけ実行）。実機についての記述は元のガイドから増やしていない。Opus による検証：なし。
- 関連：`docs/manual/`、`README.md`。

### R266 README の古い「実機未確認」の記述と PC 固有のパスの直し

- 日付：2026-12-12。担当：Sonnet。問い：公開リポジトリの README に、LOG と食い違う「実機では何も確かめていない」などの記述と、作業 PC 固有のパスが残っていないか。
- 結論：`tools/netgd`（CLI・GUI・MCP）・`netgd-mgr`・`netgd-menu`・`netgd-ogfput`・`netgd-recv`・`netgd-send`・`netgd-t2`・`gdprobe`・`g2bench`・`cdvar`・`fwimage`・`netgd-fwupd` の README、`fpga/pinfind`・`fpga/v55r-ep2c5`、`docs/research/README.md`、ルートの `README.md` を、LOG の実機の記録（R144〜R191、R209〜R264）に合わせて直した。記録が無いものは未確認のまま。ルートの README の「GUI のファーム更新を実機で確認」は、R245 G5 が確かめた範囲（同じファームで何も書かない）に狭めた。パスはリポジトリ相対、`<このリポジトリ>`・`<Dreamcast-Dev-Tools-for-BBA>`、例のドライブ `D:` にした。コードと Makefile は変えていない。
- 信頼度：LOG と README の読み。実機・ビルド・試験は実行していない。Opus による検証：なし。
- 関連：R219・R221・R245・R251・R256・R258・R261・R264。

## 判断の記録（Decisions）

| 日付 | 判断 | 理由 | 決めた人 |
|------|------|------|----------|
| 2026-11-20 | フォーク名は **NetGD** | BBA 経由の書き込みが一番の売りで、名前から伝わる | ユーザー |
| 2026-11-20 | 目標は G1（GDEMU 6.0）・G2（BBA 経由の SD 書き込み）・G3（本家同等 + 高性能） | — | ユーザー |
| 2026-11-20 | パス・クレート名・バイナリ名（`opengdemu`）の改名は後回し | CI とドキュメントが安定してから | Opus |
| 2026-11-20 | HAL 警告掃除の 60 バイト差を許容 | 動作が変わらない変更のみ（R4） | Opus |
| 2026-11-20 | G2 は「Dreamcast 側アプリが FAT32 を持つ」方式、転送は T1 → T2 | R8 | Fable 設計、Opus 承認 |
| 2026-11-20 | git の作者は `iwa-kasoutuuuuuka` と GitHub の noreply メール（このリポジトリのみ） | メールアドレスを公開しない | ユーザー |
| 2026-11-20 | 調査・レビュー・判断はすべて `docs/research/LOG.md` に記録する | ユーザーの指示 | ユーザー |
| 2026-11-20 | 対策 B：D1 復旧は SD だけ／D2 常駐部 8 KB（FPGA ローダーは入れない）／D3 当面は SWD で導入（移行イメージは作らない）／D4 常駐部が自己ロック（実機確認までは開発用ビルドでロックしない）／D5 SD 更新はアプリ無効・ボタン・アプリの要求のときだけ／D6 ファイル名 `NETGD.OGF`・`NETGD.BIT`、LED の表示は 6.0 の LED のピンが分かるまで保留／D7 S0〜S2 は今すぐ、S3 以降は実機の後 | `docs/design/fw-bootloader.md` §6-2（R54）。8 KB は、未確定の AG16K ローダーをロック領域に凍結しないため | ユーザー（Opus の推奨を承認） |
| 2026-11-20 | 上流から引き継いだ ATAPI 応答の疑い（R11 の D）は、実機と比べるまで挙動を変えない | 実機の純正 GDEMU が仕様や Flycast と違う応答をしている可能性がある（コード内コメント） | Opus |
| 2026-11-20 | GitHub の公開先は iwa-kasoutuuuuuka/NetGD（公開）、上流は `upstream` リモートに残す | ユーザーの指示 | ユーザー |
| 2026-11-20 | 番号フォルダ方式を採用し、設定が無ければフォルダ 01 をマウント。`0x52` で番号指定・次／前に対応 | 本家と GDmenu / openMenu との互換（R13・R14） | ユーザー（G3 を選択）、Opus 設計 |
| 2026-11-20 | `0x52 82` で番号が見つからないときは、今のディスクを外さずにエラーを返す | openMenu はエラーを見ずに READY を待つため | Opus |
| 2026-11-20 | プローブツールは別 PC の DreamSDK でビルドし、KOS 2.3.0（ユーザーのフォーク）に合わせる。純正には読み取り系コマンドだけを送る | このPCに KOS が無い。純正ファームを壊さないため（R19） | ユーザー（ビルド環境）、Opus（安全方針） |
| 2026-11-20 | F5（リセット後の再マウント）は RSTn の立ち下がりカウンタで判定し、SRST では動かさない | SRST は KOS の `g1ata` 初期化で出て両デバイスに効くため、再マウントすると書き込みが全部拒否される（R15・R16） | Opus |
| 2026-11-20 | `netgd-recv` の修正（R48 の 11 項目・CI の失敗・テストが固まる件）を途中で Sonnet から Fable に引き継ぐ。Sonnet の未コミットの変更は残し、Fable が取捨する | 固まった原因の究明はデバッグで Fable の担当。中核に無限ループがあれば実機でも固まるため | ユーザー |
| 2026-11-20 | SLB 0 と CLB 0 が1ビット違いである危険は受け入れる。常駐部はロックの後に GLB で読み直し、外れていれば次の起動で再ロックする | SLB の引数はどちらの読み方でも領域0を指す 0 しか安全でない。CLB 0 はロックが外れるだけで壊れない（R61） | Opus |
| 2026-11-20 | `netgd-recv` のホストテストは quick を既定、CI は full。作業フォルダはシステムの一時フォルダ | USB HDD 上での実行が遅さの原因だった。CI は `CI=true` で自動的に full（R62） | Fable 提案、Opus 承認 |
| 2026-11-20 | 常駐部の FAT リーダーは、有効な FAT の指定（BPB 0x28）と MBR の4項目すべてに対応する | ロック後は SWD でしか直せない。実在しうるカードを拒否する理由が無く、数行で済む（R67） | Opus |
| 2026-11-20 | G3-4 の高速化（`fast-complete`・`sd-multiblock`・`sd-highspeed`）は既定ではオフの feature にする | 実機で測るまで既定の動作を変えない。完了のタイミングは実機で壊れた前歴がある（R72） | Opus |
| 2026-11-20 | クレート・バイナリ・フォルダを `netgd` に改名。IDENTIFY の機種名など、ファームが外に見せる名前は変えない | 既存のツールや純正との比較が機種名に依存しうる。更新ツールは両方の名前を受け付ける（R76） | Opus |
| 2026-11-20 | 6.0 のビットストリームの置き場所（SD の `NETGD.BIT` か埋め込みか）は、Supra で実際のサイズを測ってから決める。それまで SD 方式は実装しない | AGM 独自の圧縮で埋め込める大きさになる可能性がある（R66・R69） | ユーザー |
| 2026-11-20 | 常駐部とアプリの取り決め E1〜E9 を推奨どおり採用（E1 巻き戻しのみ、E2 `handoff()`、E3 GPBR1 と情報ブロックを世代 1 に、E4 V3、E5 `"NGAX"` を今追加、E6 ピン不明のうちは 6.0 の常駐部をロックしない、E7 `RSTC_CR` に統一（S5 で）、E8 LED は D6 と一緒に、E9 `resident` から形式2の更新プログラムを外す） | `docs/design/resident-app-contract.md` §7（R79） | ユーザー（Opus の推奨を承認） |
| 2026-11-20 | AG16K のビットストリームの埋め込みは、Supra の実サイズ（LZMA）が約 53 KB 以下で、かつ `list_root_dir` の削除と `opt-level="z"` を入れた場合に限って検討する | R81 の上限の表 | Opus |
| 2026-11-20 | `trim` を ASCII 専用の共用関数にする（全角スペースを削らなくなる差を受け入れる） | 2E のフラッシュ −0.5 KB。INI・GAME.CFG のキーは ASCII（R88） | Opus |
| 2026-11-20 | コメントだけの変更による defmt ありのビルドの 6 バイト差を受け入れる | defmt の番号の入れ替わりで動作は不変。`DEFMT_LOG=off` のビルドは同一（R88） | Opus |
| 2026-11-20 | R89 の確認済みの指摘をすべて直す（4並列、worktree） | ユーザーの指示「全部」（R90） | ユーザー |
| 2026-11-20 | CD_READ の SD 失敗は Error 0x34（MEDIUM ERROR）、既定のマウントの失敗は ILLEGAL REQUEST、副への 0x08・0xA0 は ABRT | 仕様に合わせる。実機で BIOS・メニューの反応を確認する（R90） | Fable 提案、Opus 承認 |
| 2026-11-20 | 取り決めに GPBR0 の「復旧中」の値・`LOCK_UNKNOWN`・書き直しの上限3回を追加し、`IFACE_GEN` は 1 のまま | 常駐部もロック済みの基板もまだ無い（R90、契約 §10） | Fable 提案、Opus 承認 |
| 2026-11-20 | `ack_command` の取りこぼし（A-c の残り）は FPGA の変更が要るので保留 | スロット 0 の書き込みで後から来たコマンドも消える（R90） | Opus |
| 2026-11-20 | Supra は実行せず静的解析だけ。動かすなら隔離した環境で `af.exe`・`yosys.exe` だけ、urjtag（`inpout32` のカーネルドライバ）は使わない | 署名が無く公式の配布物との一致も未確認（R92） | Opus |
| 2026-11-21 | VirusTotal への Supra のアップロードはユーザーが自分の手で行う | 拡張から shadow DOM のファイル欄に届かず、`yosys.exe` は 10 MB の上限も超える。API キーを Claude が扱うことはできない（R94） | Opus |
| 2026-11-21 | Supra の安全性は「静的には問題なし、Kaspersky も未検出」で一区切りにする。残りの確認（Tcl から実行時に呼ばれるもの、公式の配布物との一致）は、隔離環境で動かすときか、公式のハッシュが手に入ったときに行う | R95 | Opus |
| 2026-11-21 | NetGD 専用メニュー（`netgd-menu`）を作る。一覧はアプリが SD を読み、起動は `52 82` と BIOS への引き渡しで行う。ファームは変えない | 2E のフラッシュに余裕が無く、ファームに一覧を持たせない（R97） | ユーザー（実施）、Fable 設計 |
| 2026-11-21 | 2E の削減案 2 は、オプトインのプロファイル（`release-z`・`release-z-hot-s`）として入れる。既定にするかは実機で速度を比べてから | 既定のビルドを変えずに 7 KB 以上の余りを用意できる（R98） | Opus |
| 2026-11-21 | Supra は WSL の Linux 版を `unshare -rn`（ネットワークなし）で動かす。Windows 版とシステム設定を変える仮想化は使わない | 隔離ができて、ホストの設定を変えない（R99） | Opus |
| 2026-11-21 | AG16K のビットストリームは、大きさの面では埋め込みが成り立つ（LZMA 37.7 KB、しきい値 53 KB）。埋め込むか SD に置くかの最終判断は、PS の転送時間と実ピンでの再測定の後に行う。それまで R66 の判断（SD 優先）は変えない | R99。非圧縮で 4.42 Mbit あり、PS の時間が未知 | Opus（判断はユーザー） |
| 2026-11-21 | ack は番号つきにする（スロット 0 の bit 15 で新旧を見分け、互換を保つ）。slot 19 はビットごとのマスク、slot 5 は下位バイトだけ | 新旧のファームとビットストリームのどの組み合わせでも動く（R100） | Fable 設計、Opus 承認 |
| 2026-11-21 | v5.5 の `OpenGDEMU.rbf` を、CI の Quartus（上流の公開イメージ）で作った新しいものに差し替える | R100 の修正を実機で効かせるため。番号つき ack は新旧の組み合わせで動き、古い rbf は履歴から戻せる（R103） | Opus |
| 2026-11-21 | AG16K の手順は `fpga/agm/` に置く。Supra の出力（PLL のファイル）とビットストリームはコミットせず、仮のピンの出力には `-provisional` を付けてファームに拾わせない | 再配布を避け、基板に流せないものが紛れ込まないようにする（R106） | Fable 設計、Opus 承認 |
| 2026-11-21 | v5.5 の rbf は R105 のもの（番号つき ack と Status）。2E `resident,sd-fast` は `release-z` で作り、CI もそれで確かめる | resident は配布していない開発用の構成で、`release` では 788 B 入らない（R107・R111） | ユーザー |
| 2026-11-21 | 純正 GDEMU 6.0 の CDI の記録（R117）で決まった ATAPI 応答（REQ_STAT・GET_SCD・REQ_SES・CDI の TOC・REQ_MODE・REQ_ERROR）を純正に合わせる。CD_READ の種別検査・生セクタ・CHECK のレジスタ・GDEMU_VERSION は保留 | CDI については「実機と比べるまで変えない」の条件を満たした。保留分はデータ不足か影響が広い（R118） | Opus 提案、ユーザーが main への取り込みを指示 |
| 2026-11-22 | GDI の lead-out を最後のトラックの終わりにし、FAD 549300 への水増しをやめる。REQ_ERROR に ASC/ASCQ、REQ_STAT の繰り返し回数 0xF、IDENTIFY PACKET を純正の 80 バイトに | 純正 GDEMU 6.0 の記録（R119・R123・R124）。水増しの方が安全という前提には実測の裏付けが無かった（R125） | Opus |
| 2026-11-22 | 切替のあとの NOT READY（D13）と CHECK のレジスタ（D5）を純正に合わせる。中身の無いフォルダへの切替（D12）は純正に合わせて「ディスクなし」にし、存在しない番号は今のまま断る。純正が拒む GDI の形（D11）は受け付けたまま | D13・D5 は純正のデータがそろった。D12 はメニューが純正の動きを前提にしているため。存在しない番号の純正の動きは未確認（R123） | ユーザー（Opus の推奨を承認） |
| 2026-11-22 | 切替の窓は、GDEMU.INI がキーを設定していればその値、無ければ 150 + 150 ms | 純正の実測値（R119）。試験用 SD の INI が 150 / 150 だったので、純正は INI の値を使っている可能性が高い。キーが無いときの純正の値は未測定（R126） | Opus（実機での確認待ち） |
| 2026-11-22 | 存在しない番号（1〜999）への `52 82` は 01 をマウントする。01 が無ければ「ディスクなし」で選択は前のまま。999 を超える欠番は拒否のまま | 純正は reset_goto によらず 01（R128・R129）。01 が無いときと 999 超は純正未調査（R132） | Opus（ユーザーの「純正に合わせる」方針） |
| 2026-11-22 | マウント経路のスタック削減は、インライン展開をやめてフレームの重なりを無くす方法にする（static 化はしない） | 2 つのマウントが同時に起きないことを示す必要が無く、BSS も増えない。「呼び出し側で 1 回だけ呼ぶ」案は候補ごとのフォールバックと合わない（R131） | Opus |
| 2026-11-22 | スタックの最高水位の計測（`stack-hw`）は既定でオフの機能にする | 2E release-z のイメージが詰め物で +512 B になり、起動時の書き込みも足すため。実機で測れたら既定にするか決め直す（R133） | Opus |
| 2026-11-22 | CD_READ の期待セクタ種別を純正と同じく検査する（GDI に 0x28、CDI に 0x24 は 5/64/00） | GD-ROM と CDI の両方で純正の規則を確認した（R119・R134）。純正と本物のドライブも同じく断る | ユーザー（取り込みを指示） |
| 2026-11-22 | GDEMU.ini に時間のキーが無いときの切替の窓を 150 + 150 ms から 500 + 250 ms に改める（R126 の判断の訂正） | キーの無い SD で純正を測った値（R135） | Opus |
| 2026-11-22 | GDEMU 6.0 の MCU はロックされている（GPNVM0 のセキュリティビット）とみなしてプロジェクトを進める。純正ファームのバックアップはできない前提。ERASE は実行しない（行うかどうか・いつ行うかはユーザーが決める） | SWD の DP が一切応答しない（R177）。データシート上はロックだけでは説明しきれないが、ユーザーが調査を打ち切り、ロック前提で進めることを指示 | ユーザー |
| 2026-11-27 | pinfind のファームは DWT の CYCCNT を時間を計る直前に毎回自分で有効にして確かめ、だめなら SysTick で計る（sweep9b） | probe-rs はセッションを閉じるときに DEMCR を 0 にする。PFGO + reset の開始ではファーム起動後に CYCCNT が止まった（R196） | Opus |
| 2026-11-27 | 全量ロードはファイルを最後まで送る（CONF_DONE で止めない）。ボールの対応はプルアップ符号 10 本を 1 回の電源で順にロードして読む（ps-sweep10） | sweep9b で user mode は CONF_DONE の後の残り 17 クロックで入ると分かった。予算 18.7 s で 30 s の制限に 1 回で収まる（R197） | Opus |
| 2026-11-29 | B1 は v55s を SD の `NETGD.BIT` から読み（埋め込みなし）、PS は段階 0〜4 を順に、SMC は T0〜T2 を順に試して最初の失敗で止める。R14 には触らず、グループのコマンドは持たない | フラッシュ 38.7 KB で B3 / B4 と同じ道を先に試せる。G1 は構造的に有効にできない（R198） | Opus |
| 2026-11-29 | B4 はハーネスの応答（B3 で実機起動した道）を主ファームの `b4` に移植し、ide.rs は使わない。バスは全部 SMC、g1gate_p のグループは 1 回だけ開ける。異常の印は GPBR4、ホストの上書きは GPBR5 | ide.rs は 6.0 で未実行で純正の記録を返す（U5・D-1）。v55p は SMC 対応・期限なし（R199） | Opus（U3・U4・U5・D-1 はユーザー） |
| 2026-12-01 | B6 の無音は、形式とボールの並びをファームから切り替えられる v55q（slot 33）と、4 s ごとに順に試す b6v4 で実機で決める。g1gate_p は変えない。b6v4 は v55q の `NETGD.BIT` だけを受け付ける | 机上の資料（iceGDROM のソース）では v55p の形式は正しく、AICA 側の形式を書いた資料がない。ビットストリームを形式ごとに作り直すより 1 回の実機で済む（R200） | Fable |
| 2026-12-02 | B6 の CD-DA の形式は slot 33 = 0x0500（SCK と SDAT のボールを入れ替え、右詰め、反転なし、EMPH Low）を既定にし、立ち上げと毎回の CD_PLAY で書く。順に試すのは `NETGD_B6_SWEEP=1` のビルドだけ | v55q と 0x0500 で実機で鳴った（ag16k-ps-runs §45）。ボールの入れ替えを FPGA で直すのは次のビットストリームで（R201） | Opus（実機の結果はユーザー） |
| 2026-12-02 | グループ 6（CDCLK）は立ち上げから有効（U-B6-2） | CDCLK は AICA のマスタークロック。CD_PLAY で有効にした b6v0 / b6v1 は無音（R201） | ユーザー |
| 2026-12-02 | b4 のファームは SysTick ごとに RTT の上りチャネルを非ブロッキングに戻す（probe が付いていても待たない） | probe-rs の detach の後に flags 2 が残り、ファームが永久に止まった。上書きでログが欠ける危険は受け入れる（R201） | Opus |
| 2026-12-02 | v55r で SCK / SDAT のボールを FPGA の最上位（v55r.v）で入れ替え、b6v7 で slot 33 の既定を 0 に戻す。v55q + b6v6 を戻し先として残す（SD の `NETGD.V5Q`） | qsf と g1gate_p を変えずに、リセット値のまま鳴る組にする（R201 の次にやること）。v55q の 0x0500 は実機で鳴った組なので戻せるようにする（R203） | Opus（依頼はユーザー） |
| 2026-12-03 | `NETGD_B4_NOP=auto` は GDI でも全ての NOP に ABRT（b7v2）。GOOD は `=good` のときだけ | 実機の NOP はどれも読みの打ち切り（feat 1）で、ABRT の 5 件（別々の起動）は続き、GOOD の 1 件（MvC2）で止まった。完了した読みの後にも NOP が来る。flycast と ATA も ABRT（R206） | Opus（Fable の提案） |
| 2026-12-03 | 応答中のボタンは短い押しで次のディスク（純正の窓 500 + 250 ms と UA）、3 s の長押しで以前の止まり（b7v3）。`NETGD_B7_BTN=quiesce` で以前のまま | 複数枚組のゲームではボタンだけが頼り（§2.2）。止まりの逃げ道は長押しで残す（R207） | Opus（計画 §2.2） |
| 2026-12-03 | GDEMU.ini を起動時に読む（b7v4）。窓はビルド ＞ ini ＞ 500/250、起動のフォルダは GPBR5 ＞ `reset_goto`（読めなければビルドのフォルダ）＞ ビルド、Dreamcast のリセットで `reset_goto` に窓つきで戻す（`NETGD_B7_RESET_GOTO=1` が既定、ini に `reset_goto` があるときだけ） | 純正と同じ意味（R129・R135）。ファイルが無いカードは b7v3 のまま。ini のせいで起動時に空のドライブにはしない（R208） | Opus（計画 §2.4） |
| 2026-12-03 | CD_READ の CRC を表引きにし、引き取りの間に計算（b7v5、既定）。`NETGD_B7_RD=v4` で以前の道、SD 24 MHz は `NETGD_B7_SD_HZ=24` だけ（既定 12 MHz） | 実機の記録で読みの時間の約 2/3 がビット演算の CRC（R209）。値は同じでホストテストで照合でき、危険が小さい。24 MHz は 6.0 の線で未確認 | Opus（計画 §2.1） |
| 2026-12-04 | 常駐部は 16 KB（0x80000〜0x83FFF、"NGRS" は 0x83FF0）、アプリは 0x84000〜0x9FDFF、0x9FE00 は予備、0x9FF00 は b4 の記録で更新では触らない。ファイルは SD のルートの `NETGD.OGF` | 6.0 はビットストリームが SD でフラッシュに余裕があり、SWD でしか直せない部品を詰め込まない（R211、計画書 §2-1） | ユーザー（Opus の推奨を承認） |
| 2026-12-04 | 更新は b4 がカードに違う `NETGD.OGF` を見つけたら自動（GPBR0 の要求＋リセット）。電源投入時のボタンは予備：違う `NETGD.OGF` があれば更新、無ければ今の b4 の逃げ道 | 純正と同じ「置いて電源を入れるだけ」。毎回の起動の費用は数 ms（R211） | ユーザー（Opus の推奨を承認） |
| 2026-12-04 | 常駐部は FPGA を起こさない。2 本目のアプリは置かない（戻すのは古い `NETGD.OGF`＋ボタン）。ネットワークは後で SD にファイルを置くところまで | フラッシュに 2 本入らない。書くのは常に常駐部（R211） | ユーザー（Opus の推奨を承認） |
| 2026-12-04 | 常駐部はロックしない（開発用ビルド）。ロックは T1〜T7 の後、別の OK で。移行は SWD で書くたびに確認。LED は `fw-bootloader.md` §2-3 の表に長い点灯を前置き | 常駐部のバグは SWD でしか直せない（R211） | ユーザー（Opus の推奨を承認） |
| 2026-12-04 | BBA 更新は設計 A：SD に前もって置いた `NETGD.OGF` を b4 がその場で上書き（FAT・ディレクトリ・MBR は書かない）、dcload-ip のプログラムが運ぶ、画面の確認で APPLY、ヘッダを最後に、`0xE0` の副命令、NetGD 以外には送らない（R212） | 常駐部も FAT の書き込みも増やさずに BBA で更新できる | ユーザー |
| 2026-12-04 | 詰め物はファイルの後ろでなくイメージの中（`fwimage.py fill`、6.0 では常に 114,688 B）。APPLY はイメージがファイルいっぱいのときだけ | 今の常駐部は最後のイメージの後ろを BadHeader で断る。常駐部は SWD でしか直せない（R212） | Opus（要確認） |
| 2026-12-04 | WRITE の 512 B はスロット 19 bit 2 の書き込みフロー制御で 1 ブロック、ホストは 1 語ごとに DRQ を見る | プライマリの FIFO は 32 語。小さいブロックの繰り返しは古い DRQ を取り違える（R212） | Opus（要確認、実機未確認） |
| 2026-12-04 | `NETGD_B4_OGFW` は既定で有効（`b4,resident` のみ）。+6.5 KB、アプリ領域の残り約 16.9 KB | 目標 2 KB は超えたが領域には余裕がある（R212） | Opus（要確認） |
| 2026-12-04 | 断片化は `ChainMap<32, 64>`（先頭 32 領域の窓＋64 個の目印、目印からの詰め直し）。32 領域以下は今までと同じ道 | 窓に当たる読みは変えず、後ろへのシークも上限つき。RAM はデータ・音声の 2 つで約 1.1 KB（SRAM1 と .bss に分けて SRAM0 の静的領域は +52 B）（R213） | Opus（要確認） |
| 2026-12-04 | フォルダは 01〜9999（2〜4 桁、先頭ゼロ可、同じ番号はディレクトリ順で先）。`gd_target` はルートを 1 回読んで近い 16 個ずつ | 純正と同じ桁数。番号ごとに 9,999 回ルートを読むのは遅すぎる。01〜99 のカードでは答えが同じ（R213） | Opus（要確認） |
| 2026-12-04 | 記録の語（`P_GD`・`TR_C52`・`FR_BTN`）のフォルダ番号は 255 / 127 で飽和、`P_DISC` だけ空きビットで 14 ビット | 語の配置を変えないため（psmodel と過去の記録）（R213） | Opus |
| 2026-12-04 | 止まりの区分（b7v13）：g1gate_p の健康（ab 1〜4）・ガード（6）・DMACK（11）・理由が見張りでない trip（panic・HardFault）は止めたまま。読み返し・語数・SRST・見張り（5・7・8・9・10・12・14〜16）は MCU のリセットで同じフォルダを出し直す。電源投入ごとに 3 回まで、そのあとは以前の止まり | 実機で起きた止まりは ab 5 の 1 回と静止だけ。バスの競合を疑うものは繰り返さない（R214） | Opus（要確認） |
| 2026-12-04 | 応答中の SD の読み誤りは読み直し 2 回、再初期化 1 回、もう 1 回。だめなら以前の「完了なし」。CMD18 の切り替え・CD-DA の読み誤りは変えない | BIOS は約 10 s 待つ。速い道は変えない（R214） | Opus（要確認） |
| 2026-12-04 | SD 書き込みは設計 A：鍵つきの `E0 10` ARM の間だけ v55r のデバイス 1 を SD 全体の ATA ディスクにする。DISARM・DC リセット・無通信タイムアウトで終わる。ARM なしは今までどおり | BIOS・ゲームに影響を出さず、FAT は Dreamcast 側（FatFs）が書く（R215） | ユーザー |
| 2026-12-04 | 副命令は `E0 10` ARM / `11` DISARM / `12` VERIFY / `13` INFO、鍵 `NGSW`、VERSION bit 5 | R212 の 03・0A〜0E、主ファームの 02・05〜09 と重ならない（R215） | Opus |
| 2026-12-04 | 確認は最後の VERIFY（MCU がカードから読む CRC-32、16 MiB ずつ連鎖）だけ。書き込みごとの照合・読み戻しはしない | ユーザーの決定。FAT・ディレクトリは照合されない（実機では chkdsk）（R215） | ユーザー |
| 2026-12-04 | 許可リスト：MBR と隙間、VBR と控え、ボリュームの外、`NETGD.BIT`・`NETGD.OGF`・マウント中のイメージ。表は `NETGD.BIT` の CRC 表を再利用（81 領域）、あふれたら ARM を断る | RAM を増やさない。細切れの保護ファイルを部分的に守るより断る方が安全（R215） | ユーザー（表の置き場所とあふれの扱いは Opus） |
| 2026-12-04 | 書き込みはコマンドごとに CMD25 1 つ。FIFO にブロックが揃ったら次の DRQ を先に上げる。デバイス 1 は PIO のみ（IDENTIFY に DMA を出さない） | 1 本のループで CMD25 がコマンドの外に残らない。512 語の FIFO で 2 ブロックを重ねられる（シミュで確認）（R215） | Opus（要確認、実機未確認） |
| 2026-12-04 | `NETGD_B4_SDW` は既定 0（製品は変えない）。1 のビルドは 112,640 B | 実機の OK まで（R215） | ユーザー |
| 2026-12-04 | SD 書き込みセッション（ARM）中は CD-DA の再生を断り、音声のポンプも止める。書き込みのブロックは取り出しの後にコマンド番号とリセットを見てから SD に送る | 開いている CMD25 に CMD18 を重ねない、消えた FIFO の中身をカードに書かない（R216、Sonnet のレビュー） | Opus（Sonnet の指摘） |
| 2026-12-04 | `NETGD_B4_SDW` を既定でオン（製品候補 b7v14）。詳しいログは `NETGD_B4_DIAG=1` のときだけ（既定 0）。製品のプロファイルは `release`（s）のまま、`release-z*` は実機で読みの速さを測るまで採らない | SDW ありで残り 1,024 B → 5,120 B。z は CD_READ の道のコードも変える（R218） | Opus（ユーザーの依頼） |
| 2026-12-05 | 単体起動の netgd-mgr 自身のフォルダは目印 `NETGD-MGR.TAG` で決める（ルートを 1 回読む探索、32 を超えたら変更を全部断る、目印は API では作らせない）。CDI の名前はファームの起動トラック（最後のセッションの最初のトラック）から | b4 には起動したフォルダを答えるコマンドが無い。目印を API で作れると消せないフォルダができる（R220、Sonnet のレビュー） | Opus（Sonnet の指摘） |
| 2026-12-05 | 目印 `NETGD-MGR.TAG` を API から付けるのは `POST /api/sd/selftag` だけ：netgd-mgr の CDI（IP.BIN の題名）だけのフォルダに、DC の A（「全部許可」でも省略しない）のあとで。外すのも A。PC は `netgd install-mgr` | PC から入れた netgd-mgr のフォルダが守られなかった（R220 の実機）。PUT で作れるとどのフォルダも消せなくできる（R221） | Fable |
| 2026-12-05 | Redump の cue/bin を b4 で変換なしに出す（`discimg::cue`、既定で有効、`NETGD_B4_CUE=0` で外せる）。フォルダの中の順番は GDI → CDI → CUE。GD-ROM の cue（`REM HIGH-DENSITY AREA` あり）だけ。MDS・CCD・ISO・CD の cue は求めがあってから、CHD はやらない | GDI への変換と同じトラック表をファイル内オフセットで作れ、読みの道を変えずに済む。イメージ 111,104 B、残り 3,072 B（R222、実機未確認） | Fable（要確認：Opus／Sonnet の検証と実機） |
| 2026-12-05 | 読みの先読みは `NETGD_B8_RD=v7` / `v7n` のスイッチだけで入れ、**既定は `v6`（今までどおり）のまま**。48 MHz・SD → SMC の直接 DMA・FPGA の CRC は見送り、次は CMD18 の固定費（`ph_sum` を測ってから） | 実機で確かめていない道を既定にしない。CRC は診断だけなので v7n で外せるが、先読みのデータの照合に v7 が要る（R223） | Fable（要確認、実機未確認） |
| 2026-12-05 | b4 の CD_READ：今まで読めた形は同じ act・同じ道のまま、ほかの形（生セクタ・ヘッダ・サブヘッダ・Form 2・音声・プリギャップ・短いバイト数の上限）は別の 1 セクタずつの道（`psload::cdrd` の `VRd`）で返す。新しいバッファは作らず窓を 7,168 + 3,072 B に分ける | 実機で通っている読みの速さと順序を変えない。SRAM に余りが無い。変わった読みはまれなので速さより確かさ（R224） | Fable |
| 2026-12-05 | 型なし `0x20` で Mode 2 のトラックを読むときは最初のセクタの Form で全体を決める（Form 1 なら今までの道）。セクタごとの長さ（純正の動き）にはしない | BIOS・KOS は型つきで読むので 1 回の先読みは gdprobe などにしか掛からない。混ざる読みは長さが先に決まらず DMA の作りが変わる。使うソフトは未確認（R224） | Fable |
| 2026-12-05 | 32 B の倍数でない DMA は末尾を 0 で埋め、FIFO が空か「埋めだけ残って 2 ms」で終わりにする。PIO でバイト数の上限より長いセクタは上限の長さに分けて送る | コアは 16 語たまらないと DMARQ を出さない（R191 と同じ手）。gdprobe は上限 0x800 で 2,352 B を読む。どちらも純正の細かい動きは未測定で、実機の cdvar で確かめる（R224） | Fable |
| 2026-12-05 | 先読み（`NETGD_B8_RD=v7` / `v7n`）は普通の読みだけ。CD_READ の変種（R224）は常に v6 の道（先読みなし、CRC は排出待ちの間、v7n なら 0）（R225） | 変種のチャンクの割り方・窓の末尾の生セクタ・埋めが先読みの窓の割り方と合わない。変種はまれなので速さは要らない | Opus |
| 2026-12-05 | b8 の統合の大きさは機能を外さずに節約：`prev::with` の枠を 1 つに、`discimg`・`gamecfg` を `opt-level = "z"`。製品 113,152 B、残り 1,024 B（R225） | 熱い道は変えない。`NETGD_B4_DIAG=1`（SDW あり）はもう入らないので、診断は SDW なしで作る | Opus |
| 2026-12-05 | PC の `send` は Redump の GD-ROM の cue/bin を**普通のファイル**として送る（`.bin` は cue の名前のまま、`.cue` は `disc.cue` で最後）。netgd-mgr のイメージ・ジョブ（マニフェストの型）は変えない。MCP の `sd_install_mgr` は空き番号をプレビューで決めて確定に渡す（R228） | DC 側の C を変えると KOS の作り直しと実機が要る。最後に `.cue` を置けば、ファームが途中のフォルダをイメージと見ない。プレビューと実行の行き先を同じにする | Opus（実機未確認） |
| 2026-12-05 | cue/bin はイメージ・ジョブの型 `cue`（記述子 `disc.cue` は `.NGP` で書いて確定で `.CUE`、`.bin` は cue の名前のまま）。DC は `/api/info` の `image_types` で知らせ、PC は無ければ R228 の普通のファイルに戻す。cue の組では短い別名の形の名前と 2 つ目の記述子を断る（R230） | チェックポイント・`NETGD.MF`・フォルダの verify・連続確保を gdi と同じにする。古い netgd-mgr でも送れるようにする。ファームの 8.3 先の探し方と `.gdi` → `.cdi` → `.cue` の順で取り違えないため | Opus（実機未確認） |
| 2026-12-05 | PC の GUI とコマンドは PyInstaller の **1 フォルダ**（`netgd-gui.exe` と `netgd.exe` が `_internal\` を共有）。Qt は QtCore／QtGui／QtWidgets だけ、ssl・numpy は外す。exe の隣の netgd-mgr.cdi／.elf・dc-tool-ip.exe を環境変数の次に探す。exe は git に入れない（R232） | 1 ファイルは起動のたびに展開して遅い。2 つの exe で Python と Qt を 1 つに。61 MB に収まる | Opus（実機未確認） |
| 2026-12-05 | 読みの既定を **v7n**（`NETGD_B8_RD` 未指定）に。v6 は `NETGD_B8_RD=v6` で戻せる | 実機 H1〜H5 合格（R235）、CRC-32 は診断用だけで SD の CRC16 はハードが見ている（判断メモ）、速さ 696 → 464 ms（R226）（R236） | ユーザー |
| 2026-12-06 | PUT の速さは受信窓（20 KiB）と範囲（16 KiB）を変えず、PC が範囲を **2 つ重ねて送る**（`limits.put_inflight`、古い keep-alive の DC も 2）。DC は範囲ごとのログ行をやめ、CRC を 4 バイトずつ | 素の KOS の TCP は窓の更新なし・順番違いを積む（R178）ので窓 64 KiB・範囲 64 KiB は不可。窓 1 つに範囲 1 つが入れば 2 つ重ねても止まらない。単体起動のログ行は SCIF の空回りで約 7 ms/範囲（R238） | Opus（実機未確認） |
| 2026-12-06 | ホストの `52 82` が GOOD で答えてから 8 s 以内の最初の DC_RSTn は `reset_goto` に戻さない（`b7ini::rst_skip`、`GD_GRACE_MS`）。印は落ちのたびに消す。`52 81`・失敗の `52 82` では印を付けない | netgd-menu の引き渡し（KOS の `arch_menu`／`arch_reboot`）がハードのリセットになり、GDmenu に戻っていた。2 回目からのリセットは今までどおり（R242） | Opus（2026-12-08 実機確認、R245） |
| 2026-12-09 | CCD・MDS・ISO は**ファームを変えずに PC で変換**して送る（CCD・MDS → CDI、ISO → LBA 45000 なら GD の cue の組・MIL のセッションなら CDI、ほかは断る）。Mode 2 は 2,336 B で入れる。CDI の書き方は mksdcard と共用（`netgd_send/cdiwrite.py`）。カードに直接置く形には対応しない（R248） | ファームは `.gdi`・`.cdi`・`.cue` を読めて、2,352 B のデータは Mode 1 として 16 バイト目から出す。変換は毎回同じバイトなので再開・`NETGD.MF` が今のまま使える。ISO の置き場所は PVD で分かる場合だけ（推測しない） | Opus（実機未確認） |
| 2026-12-10 | 02（dcload-ip）と 03（netgd-mgr）を **DC Toolbox** 1 枚にまとめる。土台は netgd-menu、01 の GDmenu は残す。名前はファームの NetGD と区別して「DC TOOLBOX」（R249・R250） | GDmenu は改造できない。01 に触らないので壊れても戻れる。フォルダ番号は決めない | ユーザー |
