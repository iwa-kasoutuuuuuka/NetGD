# 調査資料の索引

| ファイル | 内容 |
|----------|------|
| [LOG.md](LOG.md) | **すべての調査・レビュー・検証・判断の時系列の記録**（まずここを見る） |
| [stock-gdemu-flow.md](stock-gdemu-flow.md) | **純正 GDEMU の調査フロー**：写真 → プローブツール → BBA 経由の調査 → 比較 → 反映 |
| [probe-records/](probe-records/) | プローブの記録ファイルの置き場。純正 GDEMU 6.0 の記録（2026-11-21〜22、`stock_*`）は LOG R117〜R130 |
| [user-tasks.html](user-tasks.html) | 実機作業ガイド（プローブ調査・導通確認・SWD プローブ準備の手順と記入表。Artifact と同じ内容） |
| [web-prep-user-tasks.md](web-prep-user-tasks.md) | 実機作業（gdprobe の実行、導通確認、SWD プローブ準備）の事前 web 調査 |
| [../../tools/gdprobe/](../../tools/gdprobe/) | プローブツール（KOS 2.3.0）。使い方は `README_ja.md` |
| [../../tools/mksdcard/](../../tools/mksdcard/) | 調査用の SD カードの中身を作るツール。使い方は `README_ja.md` |
| [../../tools/fwbackup/](../../tools/fwbackup/) | 純正ファームの読み出し可否の確認とバックアップ（読み取り専用、吸い出したファイルは非公開）。使い方は `README_ja.md` |
| [../../tools/netgd-send/](../../tools/netgd-send/) | G2 の PC 側ツール（BBA 経由の書き込みの準備と結果の確認）。使い方は `README_ja.md` |
| [gdemu6-and-parity.md](gdemu6-and-parity.md) | GDEMU 6.0 の公開情報と、本家 GDEMU との機能差分表（R7） |
| [web-findings-2026-11.md](web-findings-2026-11.md) | web 調査：openMenu の `0x52` コマンド、GDEMU.ini、AG16K、KOS g1ata、CDI のセッション（R10） |
| [../design/bba-sd-write.md](../design/bba-sd-write.md) | BBA 経由の SD 書き込みの設計（R8） |
| [../design/g1-ag16k-port.md](../design/g1-ag16k-port.md) | G1 設計：GDEMU 6.0（AG16K）への FPGA 移植（設計のみ） |
| [gdemu60-status-20261123.md](gdemu60-status-20261123.md) | **6.0 の実機の最新状況**：ERASE、census、線の試験、次の作業（2026-11-23） |
| [gdemu60-bringup.md](gdemu60-bringup.md) | **6.0 を ERASE したあとの立ち上げ**（純正に戻れない前提）：ERASE が消すもの・直後の SWD と GPNVM、今（ロックのまま無電源で）できる測定、`census` → ピン探し → 実ピンのビットストリーム → NetGD の順番と止まる条件、用意するもの |
| [ag16k-config.md](ag16k-config.md) | AG16K のコンフィグ方式（PS、ビット順、ローダーの変更設計） |
| [ag16k-toolchain.md](ag16k-toolchain.md) | AG16K のビットストリームを作る道筋（Supra、オープンなツールの状況）（R69） |
| [flash-budget-2e.md](flash-budget-2e.md) | 2E のフラッシュの使い道と削減案、埋め込みのビットストリームの上限（R81） |
| [d10-d14-raw-sectors.md](d10-d14-raw-sectors.md) | 純正が 2,048 B 以外で返すセクタ（D10 の `0x10` 生セクタ 2,352 B、D14 の Form 2 の 2,324 B）の中身の再現と、ファームの変更点の見積もり |
| [g3-read-path.md](g3-read-path.md) | SD 読み込み経路の調査と高速化の feature（R72・R75） |
| [fable-debug-2026-11-20.md](fable-debug-2026-11-20.md) | Fable 3並列による全体のデバッグの結果（ファームの読み込み・自己更新・G2 の書き込み、R89） |
| [supra-static-analysis.md](supra-static-analysis.md) | AGM Supra 2026.03（Windows）の静的解析：署名・API・文字列・ESET の走査、`synth_agm` が無いこと（R92） |
| [ag16k-supra-build.md](ag16k-supra-build.md) | Supra 2026.03（Linux 版、ネットワークを切った環境）で NetGD の AG16K 版をビルドした記録：資源・タイミング・ビットストリームの実サイズ（LZMA 後 37,727 B）・inout の問題（R99）。追記 §11〜§14：リポジトリ内のフロー `fpga/agm/` と再現結果（同じ入力でも出力は毎回変わる、LZMA 後 36.7〜40.0 KB）、`board-v60` への埋め込みの大きさ、PS で流す時間の見積もり（LOG 未転記） |
| [ag16k-b1-plan.md](ag16k-b1-plan.md) | 起動の段階 B1（`ps-b1`）：N10 の導通の測り方、SD・NETGD.BIT・PS の段階・SMC のタイミング（v55s.v から）、SD の用意と実行の手順、psmodel `--b1` の判定、未確認の点（R198） |
| [ag16k-b4-plan.md](ag16k-b4-plan.md) | 起動の段階 B4（feature `b4`、電源投入で走る製品の形のファーム）：ハーネスの応答の移植、v55p と SMC、逃げ道と GPBR4 / GPBR5、ログと psmodel `--b4`、手順、未確認の点（R199） |
| [ag16k-b7-resident-plan.md](ag16k-b7-resident-plan.md) | B7 項目 7：16 KB の常駐部と SD の `NETGD.OGF` による更新（R211） |
| [ag16k-b8-bba-update-plan.md](ag16k-b8-bba-update-plan.md) | B8：BBA 経由のファーム更新（`netgd-ogfput`、b4 の `0xE0`、詰めた `NETGD.OGF` のその場の上書き、実機試験 P4）（R212） |
| [ag16k-b8-bba-sdwrite-plan.md](ag16k-b8-bba-sdwrite-plan.md) | B8：BBA 経由で SD にファイルを書く（ARM 中だけデバイス 1 を SD 全体の ATA ディスクに、`E0 10〜13`、許可リスト、最後の VERIFY、netgd-recv、実機試験 P4）（R215）。速さ・時間の内訳・速いマウント（R217、11 節） |
| [../../fpga/v55q-ep2c5/README.md](../../fpga/v55q-ep2c5/README.md) | B6（CD-DA）の無音の調査：v55q の slot 33（シリアル形式・ボールの並び）、試験、ビルド、b6v4 との組み合わせ（R200） |
| [../design/fw-bootloader.md](../design/fw-bootloader.md) | 自己更新の安全対策 B：ロックした常駐ブート領域（R54） |
| [../design/resident-app-contract.md](../design/resident-app-contract.md) | 常駐部とアプリの引き渡しの取り決め（世代 1）（R79） |
| [../design/g1-bitstream-storage.md](../design/g1-bitstream-storage.md) | 6.0 のビットストリームの置き場所（SD の `NETGD.BIT` か埋め込みか）（R66） |
| [../design/menu-app.md](../design/menu-app.md) | NetGD 専用メニュー `netgd-menu` の設計（SD を読んで一覧、`0x52` で起動、BBA 経由の取り込み NGTP、実装の手順。設計のみ） |
| [../design/mcu-fpga-handshake.md](../design/mcu-fpga-handshake.md) | MCU と FPGA のコマンド受け渡し：番号つき ack、スロット 19 のマスク、スロット 5（R89 A-c の残り。実機未確認） |
| [../boards/gdemu60/README.md](../boards/gdemu60/README.md) | GDEMU 6.0 基板の写真と部品（R6） |
| [hw-tools-disc.md](hw-tools-disc.md) | DC TOOLBOX ディスク（netgd-menu の Tools メニュー、dcload-ip と netgd-mgr を arch_exec で起動、フェーズ 1）の実機試験の手順（2026-12-10。実機では Toolbox の起動・tool の起動・戻る T6a〜d を確認、LOG R251・R256・R258・R261。T5 の SD 版は未確認） |
| [read-speed-r223.md](read-speed-r223.md) | GD-ROM の読みの速さ：1 セクタの時間の内訳（b7v6 の実測）、案の評価、SD の先読み `NETGD_B8_RD=v7` / `v7n`、大きさ、実機 A/B の手順（R223。実機は v7n を確認して既定に、LOG R226・R235・R236） |
| [../PLAN.md](../PLAN.md) | 計画（目標・フェーズ・役割分担） |
