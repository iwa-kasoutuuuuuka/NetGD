# B3：ハーネスで SD の GDI を返し、GD を起動する（`ps-run6h`）

2026-11-29、Opus。`ag16k-boot-plan.md` §6 B3 の実装と手順。**実機では未実行。**
コード：`mcu/netgd/src/pinfind_run6h.rs`（SD・FAT・GDI・セクタの窓・SMC / DMAC）、`pinfind_run6h_dma.rs`（GDI に対する計画、SD からの DMA 読み込み、DEVICE RESET、記録）、`common/psload/src/run6h.rs`（純粋な部分。ホストテスト `tests/run6h.rs` は TOC / REQ_SES を `discimg::atapi` とバイトごとに照合）、`tools/pinfind/psmodel.py --run6`（B3 のログを自動で判別）。

## 0. 要点

- ps-run6g（E3）の流れはそのまま：arm、10 s 待ち、ゲート（AG16K / stage-0 の短い試行）、v55s のロード、E-pre、g1gate の更新（500 ms、v55s のグループは約 2.8 s で自分から切れる）、E2 の表、E3 の DMA のデータ相、R14 を最初に放す ab の経路。
- 変えたところ：
  1. **v55s は SD の `NETGD.BIT` から**（B1 と同じ確認：長さ・POSIX cksum・CRC-32、セクタごとの CRC）。PS は B1 の段階 4（既定、683 ns/ビット）。87 KB のビットストリームは ELF に入れない。
  2. **ディスクはフォルダ NN（既定 01）の GDI**。`.gdi` を `discimg::gdi` で読み、トラックのファイル（8.3 名でも長い名前でも）を探して大きさからセクタ数を出す。SECNR の形式は GD（0x80、待機 0x82）。TOC 領域 0 / 1、REQ_SES、REQ_STAT は GDI から（`discimg::atapi` の GDI の答えと同じ）。トラックの間の大きな飛び（T3 45000〜、T5 549xxx）をそのまま扱う。
  3. **CD_READ（0x30、FAD 指定、データだけ、型 0 / Mode 1）は SD から**。2048 B のファイルはそのまま、2352 B のファイルは 16 B の頭を飛ばした 2048 B。Mode 2 Form 1（0x28）・MSF・生のセクタ・音声トラック・トラックをまたぐ読み・範囲外は CHECK（5/64、5/24、5/21）。0x31 は CHECK 5/20/00。PIO の読み（BIOS は使わない）も SD から、16 セクタまで。
  4. **DMA の読み込みは長さの制限なし**（1 トラックの中、時間で制限）。4080 語の塊ごとに：SD の 5 セクタの窓に読み（CMD17）、SMC（T2）+ DMAC で FIFO に押し、語数（slot 10）が塊と同じか確かめ、DMA を開けて空になるのを待つ（Holly は DMA を開けたまま塊の間を待つ。F0 §9.3：1 s の間でも起動した）。押し込みの食い違いは SMC をその回から止めて（以後はビットバン）、その読みは完了なしで終える（BIOS は約 10 s で SRST し、同じ CD_READ を出し直す）。ビットバンの押し込みは E3 と同じ（1 語ずつ数える）。
  5. **E0A の 12 s・64 コマンド・E3 の 4 回 / 16 セクタ / 6.6 s の制限を外した**。最長 120 s、または最後のコマンドから 20 s 何も来なければ終わり（バリアント bit 0 で 60 s / 10 s）。コマンドの記録は最後の 24 件の環、DMA の読みは最後の 8 件、更新の記録は最後の 32 件。数は全部の計数（`PF b3 sum`）。
  6. **途中のやり直しに耐える**：ATA 0xEF（GOOD）、SRST（`srst` が SECNR を書き直し、ループは続く）、ATA 0x08 DEVICE RESET（ATAPI の印、ERROR 1、STATUS 0x00、INTRQ なし）、ATA 0x00 NOP（既定 GOOD = `ide.rs` の v5.5 実機の扱い。bit 16 で ABRT 0x04 / 0x51）。データ相の途中の新しいコマンド・SRST・NOP は DMA を切って完了なしで E2 に戻る（何回でも。E3 の「2 回目は ab 68」はなし）。完了の INTRQ が 50 ms で下がらなくても止めない（ライセンス画面の間 BIOS は約 2.1 s STATUS を読まない、F0 §9.2）。DC_RSTn の立ち下がりは 8 回まで、次の更新でグループを開け直す（3 s の猶予）。
- フラッシュ **74,992 B**（ps-run6g は 122,740 B）。RAM：.bss 6,628 B、SRAM1 16,132 / 16,384 B。

## 1. SD カード

- SDHC / SDXC、FAT32（B1 と同じ）。カードには書き込まない（CMD17 だけ。ELF に書き込みの関数がないことを map で確認）。
- ルートに `NETGD.BIT`（B1 と同じ v55s.rbf をそのまま）。
- フォルダ `01`（または `NN`）に GDI 一式：`disc.gdi` とトラックのファイル。B0 のイメージなら `H:\DC\netgd-images\gd_b0hello\` の中身をそのまま（**ローカルだけ。リポジトリに入れない**、U1）。
  - 例：`01` = gd_b0hello（約 1 MB、1ST_READ 99 セクタ）、`02` = gd_kosvn_demo（207 セクタ）。
- ほかのフォルダ・ファイルはそのままでよい（いつもの GDEMU のカードでも、`01` に GDI があれば動く。`01` が CDI だけなら `PF b3 gdi r=2` で止まる）。
- 断片化したトラックのファイル（32 個を超える連続領域）は読めない（`res=2`）。コピーしたばかりのカードなら普通は連続。

## 2. バリアント（GPBR2 = 0x400E1298、B3 自身の語）

| ビット | 意味 | 既定 0 |
|---|---|---|
| 1:0 | 0 = 120 s / 静か 20 s、1 = 60 s / 10 s | 120 s |
| 5:4 | 最初の TUR（E2 と同じ） | GOOD |
| 11:8 | 止める段階（E2 の 1〜5、E3 の 6） | なし |
| 12 | 0x71 で止める | CHECK 5/20/00 で続ける |
| 14 | 表にないコードで止める | CHECK 5/20/00 で続ける |
| 15 | SET_MODE で止める | 受ける |
| 16 | ATA NOP を ABRT（0x04 / 0x51） | GOOD 0x50 |
| 17 | SMC を使わない（ビットバンの押し込みだけ） | SMC + DMAC |
| 18 | DMA の CD_READ で止める（E3 の bit 18） | DMA で返す |
| 19 | ビットバンの押し込みを速いタイミングで（E3 の bit 19） | 長いタイミング |
| 22:20 | v55s の PS の段階 = 4 − 値（0 = 段階 4、4 = 段階 0 = ハーネスの速さ） | 段階 4 |
| 30:24 | フォルダの番号 1〜99（0 = 01） | 01 |
| 23、31 | 予約（0） | |

- 共有の E2 / E3 のコードには、これを写した E3 の語（`run6h::eff_variant`、既定 0x00305000 = D3 の GD 形式、0x71 CHECK、表にないもの CHECK）を渡す。`PF b3 var raw= eff=` に両方出る。
- 例：`0x00000000`（フォルダ 01、段階 4、SMC）、`0x02000000`（フォルダ 02）、`0x00020000`（SMC なし、比較用）、`0x00400000`（PS 段階 0、遅いが確実）。

## 3. 実行の手順（PowerShell 5.1）

Dreamcast の電源を入れて BIOS のメニューの状態にしておく（ハーネスはメニューのあとに現れる「M」の形）。

```powershell
$P = '--chip','ATSAM3U2E','--protocol','swd','--speed','100'
$E = 'H:\OpenGDEmu-b3\tools\pinfind\out\b3v0.elf'
probe-rs download @P --verify --binary-format elf $E                                     # 最初の 1 回だけ
probe-rs write @P b32 0x400E1298 0x00000000                                              # バリアント（毎回）
probe-rs write @P b32 0x400E129C 0x4F474650; if ($?) { probe-rs reset @P }               # arm + リセット
probe-rs attach @P $E | Tee-Object -FilePath b3-1.log                                    # PF b3 ... / PF b3 rd ... / PF b3 sum
probe-rs read @P b32 0x400E1298 1                                                        # 0 を期待
python tools/pinfind/psmodel.py --run6 --strict --gdi H:\DC\netgd-images\gd_b0hello --log b3-1.log
```

- リセットから約 10 s 待ち、SD の読み（約 1 s）、ゲートと v55s のロード（数 s）のあと、ドライブが現れる。ログに `PF b3 gdi r=0` と `PF r6 cfg` が出て、BIOS がディスクを見つけたら（メニューに GD のアイコン、または `PF b3 rd ... fad=45150` の行）、**パッドの Start を押す**（F0 §9.1：M の形ではどちらのディスクも自動では起動しない。Start で BIOS が電源投入と同じ確かめからやり直す）。
- 押してから 1ST_READ まで数 s。gd_b0hello なら画面にカラーバーと「NETGD B0 BOOT OK」。そのあと BIOS は GD に何も送らないので、20 s 後にハーネスは終わる（R14 を放す、FPGA を止める。読み込んだプログラムはそのまま動き続ける見込み）。
- テレビの様子（ロゴ、ライセンス画面、カラーバー、メニューに戻る、黒い、固まる）と、ログの最後の `PF b3 sum` を教えてほしい。

## 4. 見ること（psmodel `--run6`、B3 のログを自動で判別）

| 行 | 判定 |
|---|---|
| `PF b3 var` | バリアントが既知、E3 の語が写しどおり、フォルダ・段階・SMC |
| `PF b3 sd / fat / bit` | SDHC、4 ビット、FAT32、NETGD.BIT = v55s |
| `PF b3 trk / gdi` | トラックがすべて見つかった、`--gdi` のローカルのコピーと番号・LBA・セクタの大きさ・数が同じ。FAD 450000 以上にデータトラックがない GDI は WARN（BIOS は GD の 1ST_READ をそこでしか読まない、F0 §9.1） |
| `PF r4 load` | v55s が予測のクロックで CONF_DONE |
| `PF r6 tests ab=` | 0（止まらずに終わった） |
| `PF b3 r` | 読みごと：`res=0` で全語が G1 DMA で出た、CRC-32 = ローカルの GDI のセクタ（`--gdi`）。塊の数（SMC / ビットバン）、SD の時間、押し込みの時間、最初の語・空になるまで。`res=1`（ホストが終わらせた）は WARN、ほかは FAIL |
| `B3 M4` | FAD 450000 以上の読み（1ST_READ）を出しきった |
| GET_TOC | `--gdi` があれば、返した TOC の CRC が GDI の TOC と同じ |
| `PF b3 sum c=` | 計数（コマンド、読み、セクタ、NOP、DEVICE RESET、SRST、DC_RSTn、SD の失敗、SMC の食い違い、CHECK、遅い INTRQ）と終わり方 |

## 5. 未確認・危険（Sonnet の書き込み前レビュー向け）

1. **SMC + DMAC を G1 のグループを開けたまま使うのは初めて**（B1 は R14 を握らず、グループなし）。押す先は FIFO（slot 9）だけ、DMA モードは切ったまま（Holly は取れない）。塊のあとビットバンで語数を確かめ、食い違えば以後 SMC を使わない。SMC の線を戻す（`smc_kill`）のは `s11::release_all` の R14 のすぐあと（期限・panic・HardFault の経路も同じ）。
2. SMC は D0〜D15 を push-pull で駆動する（B1 と同じ理由で v55s とぶつからない見込み）。書き込みで NBS0/1 も Low（v55s は書き込みで NBS を見ない、B1 で確認）。
3. **PS は段階 4 の速さを `RegPins` で**（B1 は自分の `Pins`）。`RegPins` の 1 バイトごとの処理が加わるので B1 より少し遅い見込み。だめならバリアント 22:20 = 4（段階 0）。
4. **DC_RSTn の立ち下がりを越えて続けるのは初めて**（これまでは ab 42）。Start で BIOS が G1 をリセットするかは未確認。リセットのあとのグループの開け直しと、wrapper の状態（`health6`）が想定どおりかは実機で見る。
5. 完了の INTRQ が下がらないまま次へ進む（BIOS が STATUS を読むまで INTRQ は上がったまま）。更新では INTRQ のパッドを判定しない（立ち上がりの数は判定する）。
6. NOP の既定は GOOD（v5.5 の主ファームの実機の経験）。flycast は ABRT で起動した。違えば bit 16。
7. DEVICE RESET は STATUS 0x00（DRDY なし）・INTRQ なしで終える（主ファームは INTRQ あり）。BIOS が 0x08 を送るのは 10 s の打ち切りのときだけ（F0 §9.3）。
8. 1 回の読みの上限：最初の語まで 5 s、塊が止まって 5 s、全体 0.3 s × セクタ + 10 s。超えれば完了なしで終える（BIOS は約 10 s で SRST して読み直す）。ab にはしない。
9. MIL-CD（CDI）はまだ読めない（GDI だけ）。NOP の打ち切りとデータ相の途中の終わり方は MIL-CD の 32 B の DMA でも同じ経路を通る。
10. スタック：.bss を 8.6 KB → 6.6 KB にしたので、保持中のスタックの余裕は ps-run6g（約 3.5 KB）より多い（約 5.5 KB）。2352 B のファイルの読みのブロックは SRAM1。
11. ELF：`tools/pinfind/out/b3v0.elf`（コミットしない、sha256 `85fc38fca76cbf9585c9160085274934beea80cc641e816d583bcf0226a9f16b`）。ビルド：`cd mcu/netgd && DEFMT_RTT_BUFFER_SIZE=4096 cargo build --release --no-default-features --features ps-run6h`。

### 5.1 Sonnet のレビュー（b3v0 ed1eaf2a）を受けて直したこと

- **DC_RSTn を越える道が通っていなかった**：更新の最初の `health6` が、DC_RSTn が Low のときと g1gate の `seen_rst`（0xB3 でしか消えない。0xB3 はカウンタも全部消すので途中では送らない）で ab 42 にしていた。B3 では先に 0x16（立ち下がりの数）を読み、`run6h::health_h` で判定する：数が 8 以下なら `seen_rst` は許し、RSTn の Low は最後の立ち下がりから 3 s だけ許す。fault と core_run の消失（g1gate では DC_RSTn で core_run は消えない）は今までどおり止める。ホストテスト `reset_rule`。SRST / リセットの待ち（`srst`）も 200 ms → 3 s にして、その間も更新する。
- 立ち下がりを見た更新ではグループ 2（0xBA）を送らない。DMA の読みの途中で数が増えたら、すぐにデータ相を終える（slot 19 = 0、完了なし、`res=1`）。
- DMA の読みの中でも、実行の終わり（120 s）を見る（`res=8`）。
- SD の読み（窓の 1 セクタごと）の前に更新の期限を見る。
- 読みの始めに FIFO が空でなければ ab 63 ではなく完了なしで終える（`res=7`。コマンドの書き込みで FIFO は消えるので、起きない見込み）。
- GDI の LBA + 150 + セクタ数が 24 ビットを超えるトラックは拒む（`GDI_RANGE`）。
- SysTick の期限では `TRIPPED` を先に立ててから `fpga_off`（`smc_kill`）。
- 残る未確認：DC_RSTn の Low の間に Holly の線（DMACK など）が動けば、更新の DMACK の判定で止まる（ab 43）。
- 再レビュー（e48930a9）を受けて：立ち下がりの数の確認を、SD の読みのあと、DMA を開ける直前（最初の塊の更新のあと。データ相を閉じて終える）、ビットバンの押し込みの途中の更新のあとにも置いた。更新の 0xBA は、その更新の 2 回の数の読みのどちらにも新しい立ち下がりがないときだけ。PIO のデータ入力で FIFO が空でないときも ab 57 ではなく完了なしで終える。
