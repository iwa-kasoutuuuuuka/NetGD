# 導入方法 / Installation

NetGD を GDEMU 6.0 に入れるまでの手順です。ビルド済みのファイルは [Releases](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest) にあります。`netgd-firmware.zip` と `netgd-sd.zip` を使う場合は §3 と §4 を飛ばせます。
How to get NetGD onto a GDEMU 6.0. Prebuilt files are on [Releases](https://github.com/iwa-kasoutuuuuuka/NetGD/releases/latest); with `netgd-firmware.zip` and `netgd-sd.zip` you can skip §3 and §4.

関連 / See also: [使い方 / Usage](usage.md) ・ [パソコンソフト / PC software](pc-software.md) ・ [README](../../README.md) ・ [English](install.en.md)

## 0. 先に読んでください：元に戻せません / Read this first: there is no way back

> [!WARNING]
> **NetGD を入れると、基板の純正ファームウェアは消えます。二度と元に戻せません。**
> GDEMU 6.0 のマイコン（ATSAM3U2E）は、純正ファームウェアが「ロック」をかけているため、そのままでは書き込めません。書き込むには、先にマイコンを **ERASE（全消去）** します。ERASE は純正ファームウェアを含むフラッシュ全体を消し、純正ファームウェアは吸い出せないので復元できません。
> 壊れても構わない基板だけで試してください。予備の基板を 1 枚持つことをおすすめします。
> 純正ファームウェア、ゲームのダンプ、BIOS は、このプロジェクトでは配布していません。ここでも、ほかの場所でも、配布元を案内することはありません。
>
> **Installing NetGD erases the board's stock firmware, and it can never be restored.**
> The GDEMU 6.0's microcontroller (ATSAM3U2E) is locked by the stock firmware, so it cannot be written as it is. To write it you first **ERASE** the chip. ERASE wipes the whole flash including the stock firmware, and the stock firmware cannot be dumped, so it cannot be brought back.
> Only try this on a board you can afford to lose; a spare board is a good idea.
> Stock firmware, game dumps and BIOS are not distributed by this project, and this guide does not point you to any source for them.

NetGD は **ホームブリュー（自作ソフト）向け**の実験的なソフトウェアです。実機での確認は GDEMU 6.0 で行っています（詳しい状態は [README の「状況」](../../README.md#状況--status)）。
NetGD is experimental software **for homebrew**. It has been verified on a GDEMU 6.0 (current state: see "Status" in the [README](../../README.md#状況--status)).

## 1. 用意するもの / What you need

| もの / Item | 説明 / Notes |
|---|---|
| GDEMU 6.0 基板 / A GDEMU 6.0 board | マイコンが ATSAM3U2E、FPGA が AGM AG16K の基板。ほかの版（v5.5 など）は対象外 / ATSAM3U2E MCU and AGM AG16K FPGA. Other versions (v5.5 etc.) are not supported |
| SWD プローブ / An SWD probe | Raspberry Pi Pico に `debugprobe`（2.2.0 以上）を入れたもの。古い `picoprobe` は使えません / A Raspberry Pi Pico running `debugprobe` 2.2.0 or newer. The old `picoprobe` firmware does not work |
| ジャンパー線 3 本 / 3 jumper wires | GND、SWCLK、SWDIO の 3 本 / GND, SWCLK and SWDIO |
| ピンヘッダ 1×7（2.54 mm）とはんだ付けの道具 / A 1x7 2.54 mm pin header and a soldering iron | 6.0 の SWD 端子は穴だけが 7 つ並んでいます。ヘッダをはんだ付けします / The 6.0's SWD header is seven bare holes; you solder a pin header into it |
| Dreamcast | 基板はここから給電します / The board is powered from it |
| FAT32 の SD カード / A FAT32 SD card | ゲームのイメージを入れます / Holds the disc images |
| パソコン / A PC | Windows を想定。下のソフトを入れます / Windows is assumed. Install the software below |
| Rust（rustup）、`xz`、Python 3 | ファームウェアのビルドと更新ファイルの作成 / To build the firmware and make update files |
| `probe-rs` | ファームウェアを書き込むツール / The flashing tool |
| Quartus II 13.0 SP1 | FPGA ビットストリームのビルド用 / To build the FPGA bitstream |
| 自分で用意するもの / Things you supply yourself | GDmenu、IP.BIN、ゲームのデータ。このプロジェクトには含まれません / GDmenu, IP.BIN and your game data; none of it is in this project |

任意：ブロードバンドアダプタ（BBA）と DreamSDK の `dc-tool-ip`。PC から SD カードを操作したり、ファームウェアを更新したりするときに使います（[パソコンソフト](pc-software.md)）。
Optional: a Broadband Adapter (BBA) and DreamSDK's `dc-tool-ip`, for managing the SD card and updating the firmware from the PC ([PC software](pc-software.md)).

## 2. 全体の流れ / Overview

1. FPGA ビットストリーム `NETGD.BIT` をビルドする（§3）/ Build the FPGA bitstream `NETGD.BIT` (§3)
2. ファームウェアをビルドする（§4）/ Build the firmware (§4)
3. Pico を SWD プローブにして、基板につなぐ（§5）/ Make the Pico an SWD probe and wire it to the board (§5)
4. マイコンを ERASE する（§6、**元に戻せません**）/ ERASE the microcontroller (§6, **irreversible**)
5. ファームウェアを書き込む（§7）/ Flash the firmware (§7)
6. SD カードを用意する（§8）/ Prepare the SD card (§8)
7. Dreamcast に付けて電源を入れる（§9）/ Put it in the Dreamcast and power on (§9)

## 3. FPGA ビットストリームを作る / Building the FPGA bitstream

ビットストリームはリポジトリに入っていません。ソースから自分で作ります。ファームウェアは `NETGD.BIT` が**決まったファームの版と完全に同じバイト列**でないと何も駆動しません（長さ、チェックサム、CRC-32 を確かめます）。
The bitstream is not in the repository; you build it from the sources. The firmware drives nothing unless `NETGD.BIT` is **byte-for-byte the file it expects** (it checks length, checksum and CRC-32).

現在のビットストリームは **v55r**（EP2C5 用、Quartus II 13.0 SP1 でビルド）です。詳しい手順は [`fpga/v55r-ep2c5/README.md`](../../fpga/v55r-ep2c5/README.md)（日本語）の §4 にあります。要点は次のとおりです。
The current bitstream is **v55r** (for the EP2C5, built with Quartus II 13.0 SP1). The full procedure is in §4 of [`fpga/v55r-ep2c5/README.md`](../../fpga/v55r-ep2c5/README.md) (Japanese). In short:

1. 作業用のフォルダを作り、次のファイルを集めます。 / Make a work folder and gather these files:
   - `fpga/v55r-ep2c5/` の `v55r.qpf` `v55r.qsf` `v55r.sdc` `v55r.v` `g1gate_p.v`
   - `fpga/amaranth/out/OpenGDEMUCore.v`
   - `fpga/Quartus/ip/audio_pll/Audio_PLL.v`
2. そのフォルダで次を実行します。 / In that folder run:
   ```
   quartus_sh --flow compile v55r
   ```
3. できた `.rbf` ファイルを `NETGD.BIT` という名前で保存します（`v55r.qsf` が `.rbf` の出力を有効にしています）。 / Save the resulting `.rbf` as `NETGD.BIT` (`v55r.qsf` turns `.rbf` output on).
4. **確かめる：** 作者のビルドは **82,818 バイト、CRC-32 `0xBD73A0C7`** です。 / **Check it:** the author's build is **82,818 bytes with CRC-32 `0xBD73A0C7`**.
   ```powershell
   (Get-Item NETGD.BIT).Length
   py -3 -c "import zlib; print(hex(zlib.crc32(open('NETGD.BIT','rb').read())))"
   ```
   値が違うと、ファームウェアは「別のファイル」とみなして何も駆動しません（Dreamcast は「ディスクなし」になります）。Quartus のバージョンを揃えて作り直してください。SHA-256 などの詳しい値は上の README にあります。
   If the numbers differ, the firmware treats it as a different file and drives nothing (the Dreamcast sees no disc). Rebuild with the same Quartus version. The SHA-256 and other details are in the README above.

> ファームウェアとビットストリームは組み合わせて使います。現在のファームウェアは v55r と組みます（古い v55q は古いファームウェア用）。
> Firmware and bitstream go together. The current firmware pairs with v55r (the older v55q belongs to older firmware).

## 4. ファームウェアをビルドする / Building the firmware

Rust は `rustup` が `rust-toolchain.toml` を見て、必要なツールチェーンと `thumbv7m-none-eabi` を自動で入れます。
`rustup` reads `rust-toolchain.toml` and installs the toolchain and the `thumbv7m-none-eabi` target by itself.

おすすめは **常駐部（resident）つき** の形です。最初の 1 回だけ SWD で書けば、あとのファームウェア更新は SD カードか BBA だけでできます（§11）。
The recommended layout is **with the resident**: only the first install needs SWD; later updates then come from the SD card or the BBA (§11).

```sh
# 1) 常駐部 / the resident (0x80000-0x83FFF)
cd mcu/resident && cargo build --release && cd ../..
python tools/fwimage/fwimage.py --layout 16k seal-resident mcu/resident/target/thumbv7m-none-eabi/release/resident -o resident.bin --elf-out resident.elf

# 2) 本体 / the application (from 0x84000)
#    NETGD_B4_DIR = 電源投入で起動する SD のフォルダ番号（1〜99、省略すると 01）
#    NETGD_B4_DIR = the SD folder booted at power-on (1-99, default 01)
cd mcu/netgd
NETGD_B4_DIR=01 NETGD_B4_NOP=auto DEFMT_RTT_BUFFER_SIZE=4096 \
  cargo build --release --no-default-features --features b4,resident
cd ../..
python tools/fwimage/fwimage.py --layout 16k seal mcu/netgd/target/thumbv7m-none-eabi/release/netgd -o app.elf

# 3) SD カードに置く更新ファイル / the update file for the SD card
python tools/fwimage/fwimage.py --layout 16k build --elf app.elf --target 2e --format 3 -o NETGD.OGF
```

- **このビルドが、実機で確認した「製品の設定」です**（ログ R226・R235・R236）：機能 `b4,resident`、`NETGD_B4_DIR=01`、`NETGD_B4_NOP=auto`、`DEFMT_RTT_BUFFER_SIZE=4096`、DIAG なし、SD 書き込み（SDW）あり。これ以外の環境変数を付けなくても、現在のソースの既定で、Redump の cue/bin の配信（`NETGD_B4_CUE`、既定で有効）、先読みつきの速い読み（`NETGD_B8_RD`、既定 `v7n`）、`CD_READ` の変種と埋め（`NETGD_CDRD_PAD`、既定で有効）がすべて入ります。つまり `b4,resident` だけで、README の状態表の「統合版 b8i-v7n」になります。 / **This build is the "product configuration" verified on hardware** (log R226, R235, R236): features `b4,resident`, `NETGD_B4_DIR=01`, `NETGD_B4_NOP=auto`, `DEFMT_RTT_BUFFER_SIZE=4096`, no DIAG, SD writes (SDW) on. With no other variables, the current source's defaults already include Redump cue/bin serving (`NETGD_B4_CUE`, on by default), the fast read-ahead path (`NETGD_B8_RD`, default `v7n`) and the `CD_READ` variants with padding (`NETGD_CDRD_PAD`, on by default). So `b4,resident` alone gives the README's "integration build b8i-v7n".
- 古いソースの版（R236 より前）では読みの既定が `v6` です。その場合は `NETGD_B8_RD=v7n` を付けてください。逆に、前の読み方に戻すには `NETGD_B8_RD=v6` を付けます。 / Source from before R236 defaults the read path to `v6`; add `NETGD_B8_RD=v7n` there. To go back to the previous path, set `NETGD_B8_RD=v6`.
- フラッシュの空きが小さいので、`NETGD_B4_DIAG=1`（詳しいログ）を付けると入りません。 / Flash is tight: `NETGD_B4_DIAG=1` (verbose logging) does not fit.
- 実機確認の記録：統合版 b8i（cue/bin、`CD_READ` の変種 57/57、Crazy Taxi の起動）は R226、v7n を既定にした確認は R235・R236。 / Hardware records: the integration build b8i (cue/bin, `CD_READ` variants 57/57, a title booting) is R226; the checks behind making v7n the default are R235/R236.
- `cargo build` の `--target-dir` は変えないでください（リンカの出力先が相対パスのため失敗します）。 / Do not pass `--target-dir` to `cargo build` (the linker's map path is relative and the link fails).
- 常駐部なしの簡単な形もあります（機能 `b4` だけ。ファイルは `target/thumbv7m-none-eabi/release/netgd` の 1 つ）。この形だと、ファームウェアの更新はそのたびに SWD が要ります。 / A simpler layout without the resident also exists (feature `b4` only, one ELF at `target/thumbv7m-none-eabi/release/netgd`). Every firmware update then needs SWD again.
- ほかのビルド時の設定は [`mcu/netgd/Cargo.toml`](../../mcu/netgd/Cargo.toml) の `b4` の説明にあります。普通は変えなくて構いません。 / Other build-time settings are described at the `b4` feature in [`mcu/netgd/Cargo.toml`](../../mcu/netgd/Cargo.toml); you normally do not need them.

## 5. SWD プローブと配線 / The SWD probe and wiring

### 5.1 Pico を debugprobe にする / Turning the Pico into a debugprobe

1. Pico の **BOOTSEL** ボタンを押したまま USB につなぎます。`RPI-RP2` というドライブが出ます。 / Hold **BOOTSEL** while plugging the Pico into USB; a drive named `RPI-RP2` appears.
2. Raspberry Pi の `debugprobe` の `debugprobe_on_pico.uf2`（2.2.0 以上）をそのドライブにコピーします。Pico が自動で再起動します。 / Copy `debugprobe_on_pico.uf2` (version 2.2.0 or newer) from the Raspberry Pi `debugprobe` releases to that drive. The Pico restarts by itself.
3. `probe-rs list` でプローブが見えることを確かめます。 / Check that `probe-rs list` shows the probe.

### 5.2 6.0 基板のヘッダ / The 6.0 board's header

SD スロットのそばに、穴だけの縦 1 列 7 つの SWD ヘッダがあります。基板を外して電源が入っていない状態で、1×7 のピンヘッダをはんだ付けします。はみ出した足は切り、ふたや金属に触れないことを確かめてください。
Next to the SD slot there is a vertical row of seven bare holes. With the board out and unpowered, solder a 1x7 pin header into it, trim the legs underneath, and make sure it does not touch the cover or any metal.

SD スロット側の端が 1 番、遠い端が 7 番です。**つなぐのは 3 本だけ**です。
The end nearest the SD slot is pin 1, the far end pin 7. **Connect only three wires:**

| ヘッダの番号 / Header pin | 信号 / Signal | Pico |
|---|---|---|
| 4 | SWDIO | GP3（物理 5 番 / physical pin 5） |
| 5 | SWCLK | GP2（物理 4 番 / physical pin 4） |
| 7 | GND | どの GND でも / any GND |
| 1, 2, 3, 6 | 3V3, TDI, TDO, NRST | **つながない**（1 番は §6 の ERASE の間だけ使います）/ **leave unconnected** (pin 1 is used only during the ERASE of §6) |

配線の前に、7 番の穴と SD スロットの金属の外枠が導通していること（GND）を確かめると安心です。ピン番号の根拠は [`INSTALL.md`](../../INSTALL.md) の「GDEMU 6.0 — SWD」にあります。
Before wiring, it is worth checking that the pin-7 hole is connected to the SD slot's metal shell (GND). The evidence for these pin numbers is in the "GDEMU 6.0 — SWD" section of [`INSTALL.md`](../../INSTALL.md).

### 5.3 電源 / Power

**基板は Dreamcast から給電します。Pico の USB からは給電しません**（3V3 をつながないのはこのためです）。そのため、SWD が使えるのは **Dreamcast の電源が入っている間だけ**です。
**Power the board from the Dreamcast, not from the Pico's USB** (that is why 3V3 stays unconnected). So SWD only works **while the Dreamcast is on**.

順番は次のとおりです。 / The order:

1. Dreamcast の電源を切った状態で、基板を取り付け、配線を本体の外に出します（上ぶたは開けたままです）。 / With the Dreamcast off, fit the board and route the wires out of the case (the top cover stays open).
2. ジャンパー線を **GND、SWCLK、SWDIO の順**で Pico につなぎます。 / Connect the wires to the Pico in the order **GND, SWCLK, SWDIO**.
3. Pico をパソコンの USB につなぎ、`probe-rs list` で見えることを確かめます。 / Plug the Pico into the PC and check `probe-rs list`.
4. **最後に** Dreamcast の電源を入れます。 / Power the Dreamcast on **last**.

> 上ぶたを開けたまま通電するので、本体の電源部には近づかないでください。電源が入っている間は線を抜き差ししないでください。マイコンのピン、とくに ERASE（137 番）には触れないでください。
> The top cover is open while powered, so keep away from the mains power section. Do not plug or unplug wires while powered, and do not touch any MCU pin, ERASE (pin 137) above all.

## 6. ERASE：純正ファームウェアを消す / ERASE: removing the stock firmware

> [!WARNING]
> **この操作は元に戻せません。** 純正ファームウェアは永久に消えます。基板は、NetGD が動くまで Dreamcast で何も読めなくなります。
> **This cannot be undone.** The stock firmware is gone for good, and until NetGD runs the board reads nothing in the Dreamcast.

この手順は、純正ファームウェアが入ったままの（SWD がつながらない）基板だけに必要です。すでに ERASE した基板や、NetGD が入っている基板では**やりません**（NetGD はロックをかけないので、あとの書き直しに ERASE は要りません）。
This step is only for a board that still runs the stock firmware (SWD does not answer). Do **not** repeat it on a board already ERASEd or already running NetGD (NetGD does not lock the chip, so later rewrites need no ERASE).

**SWD が応答しないこと自体は正常です。** `probe-rs` が「ターゲットが応答しない / ロックされている」と言う場合、配線ミスとロックは見分けられません。先に §5 の配線と電源をもう一度確かめてください。
**A silent SWD is expected.** If `probe-rs` says the target does not respond or is locked, a wiring fault cannot be told apart from the lock; re-check §5 first.

**ERASE の前に、次のすべてが揃っていることを確かめてください。どれか欠けたら ERASE しないでください。**
**Before ERASE make sure all of the following are true. If any is missing, do not ERASE.**

- [ ] Pico の自己テストで、プローブが正しく SWD を出せると確かめてある（[`gdemu60-install-routes.md`](../research/gdemu60-install-routes.md) §4-1）。未確認のまま ERASE して SWD が無応答だと、原因を切り分けられません。 / The Pico probe has been self-tested and is known to drive SWD correctly (§4-1 of [`gdemu60-install-routes.md`](../research/gdemu60-install-routes.md)). If you ERASE untested and SWD stays silent, you cannot tell why.
- [ ] ヘッダ 1 番が 3.3 V であること（N1）と、6 番が NRST であること（N2）を、無電源の導通で確かめてある（[`bringup`](../research/gdemu60-bringup.md) §2-1）。 / Header pin 1 = 3.3 V (N1) and pin 6 = NRST (N2) were checked by continuity with the power off (§2-1 of [`bringup`](../research/gdemu60-bringup.md)).
- [ ] 1 kΩ 程度の抵抗、電流制限のある電源が手元にある。 / You have a roughly 1 kOhm resistor and a current-limited supply.
- [ ] 純正ファームウェア・純正のビットストリーム・純正の更新経路が**永久に失われ、NetGD が動くまでその基板は使えない**ことを受け入れている。 / You accept that the stock firmware, bitstream and update path are **lost for good, and the board is unusable until NetGD runs**.

**3.3 V の取り方（ERASE のときだけ）：** ヘッダの 1 番は 3.3 V だと**推定**されています（確定ではありません）。ERASE の前に、1 番と SD スロットの VDD の接点（4 番）が導通することを無電源で確かめてください。この 1 番は **ERASE の間だけ**使います。**SWD の配線（§5）は、これまでどおり 3 本のまま**で、1 番はつながないままです。
**Where the 3.3 V comes from (ERASE only):** header pin 1 is only **inferred** to be 3.3 V. Before ERASE, check with the power off that pin 1 is connected to the SD slot's VDD contact (contact 4). Pin 1 is used **only during ERASE**; **SWD itself stays at the three wires of §5** and pin 1 stays unconnected for flashing.

プロジェクトの記録で成功した ERASE（ログ R194）は、次の方法でした。
The one successful ERASE in the project log (R194) was done like this:

1. 基板の電源を完全に切る（Dreamcast を切る）。 / Power the board down completely.
2. マイコンのそばにある ERASE のテストパッド（マイコンの 137 番ピンの高さのあたり、GND まで約 15 kΩ）と、ヘッダの 1 番（3.3 V）を、**約 1 kΩ の抵抗を直列に入れた線**でつなぐ（隣のピンに滑ったときの保険です）。 / Connect the ERASE test pad next to the microcontroller (near pin 137; about 15 kOhm to GND) to header pin 1 (3.3 V) with a wire that has **a roughly 1 kOhm resistor in series** (insurance against slipping onto a neighbouring pin).
3. 電源を入れ、パッドを 3.3 V に保ったまま、少なくとも 0.5 秒（数秒で十分）待つ。 / Power on with the pad held at 3.3 V for at least half a second (a few seconds is fine).
4. **線をパッドから外してから**、電源を入れ直す。 / **Remove the wire from the pad**, then power-cycle.

**作業のしかた：** [`bringup`](../research/gdemu60-bringup.md) §1-2 は、Dreamcast の上ぶたを開けて電源部の近くで作業するのではなく、**基板を本体から外し、電流制限のある実験用電源から給電して行う**ことを勧めています。できるだけそうしてください。本体の中で行う場合は、電源部に近づかないでください。
**How to work:** §1-2 of [`bringup`](../research/gdemu60-bringup.md) recommends doing this **with the board out of the console and powered from a current-limited bench supply**, rather than working near the power section with the cover open. Please do so if you can. If you work inside the console, keep away from the power section.

重要な注意 / Important:

- パッドに線をつないだままにすると、電源を入れるたびに消えてしまい、書き込んだファームウェアが毎回消えます。必ず外してください。 / A wire left on the pad erases the chip at every power-up and your fresh firmware disappears. Always remove it.
- **ERASE パッドの正確な位置は、このリポジトリの写真と文書では「確認済み」とまでは言えません**（候補の位置を [`docs/research/gdemu60-bringup.md`](../research/gdemu60-bringup.md) に書いてあります）。隣のピン（136 の SHDN、138 の TST など）に触れないでください。確信が持てないなら、そこで止めてください。 / **The exact position of the ERASE pad is not "confirmed" in this repository's photos and notes** (candidate positions are in [`docs/research/gdemu60-bringup.md`](../research/gdemu60-bringup.md)). Do not touch neighbouring pins (136 SHDN, 138 TST, ...). If you are not sure, stop here.
- 詳しい理論と全体の判断基準は [`bringup`](../research/gdemu60-bringup.md) の §1・§3-0 と [`INSTALL.md`](../../INSTALL.md) の §6 にあります。 / The background and the full go/no-go list are in §1 and §3-0 of [`bringup`](../research/gdemu60-bringup.md) and §6 of [`INSTALL.md`](../../INSTALL.md).

### ERASE が効いたか確かめる / Checking that ERASE worked

パッドの線を外し、基板に電源が入っている状態で次を実行します。
With the wire removed and the board powered:

```sh
probe-rs read --chip ATSAM3U2E --protocol swd --speed 100 b32 0x400e0740 1
```

`400e0740: 281a0761` のように CHIPID が返れば成功です（ロックのエラーが出なくなります）。フラッシュは空です。
A CHIPID such as `400e0740: 281a0761` means success (the lock error is gone). The flash is empty now.

> `probe-rs info` は確認に使わないでください。Atmel のマイコンを自動検出できず、配線が正しくても失敗します。
> Do not use `probe-rs info` as the check: it cannot auto-detect Atmel parts and fails even when SWD is healthy.

## 7. ファームウェアを書き込む / Flashing the firmware

**毎回** `--chip ATSAM3U2E --protocol swd --speed 100` を付けます（プローブは 100 kHz で使います）。`ATSAM3U4E` は v5.5 用なので使いません。
Pass `--chip ATSAM3U2E --protocol swd --speed 100` **every time** (the probe runs at 100 kHz). `ATSAM3U4E` is for v5.5 boards; do not use it.

書き込みの間は **SD カードを抜いて**おきます。
**Remove the SD card** while flashing.

```sh
# 常駐部つき（§4 のおすすめの形）/ with the resident (recommended layout from §4)
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --verify --binary-format elf resident.elf
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --verify --binary-format elf app.elf
probe-rs reset    --chip ATSAM3U2E --protocol swd --speed 100

# 常駐部なしの形 / the plain layout without the resident
probe-rs download --chip ATSAM3U2E --protocol swd --speed 100 --binary-format elf mcu/netgd/target/thumbv7m-none-eabi/release/netgd
probe-rs reset    --chip ATSAM3U2E --protocol swd --speed 100
```

- ERASE の直後、マイコンは ROM（SAM-BA）から起動する設定です。`probe-rs download` は書き込みの最後にこれを正しい設定（GPNVM1）に切り替えます。ファームウェアが動かないときは [INSTALL.md](../../INSTALL.md) の「トラブルシューティング」と [`bringup`](../research/gdemu60-bringup.md) §1-3 を見てください。 / Right after ERASE the chip boots from ROM (SAM-BA). `probe-rs download` flips that setting (GPNVM1) at the end. If the firmware never runs, see the troubleshooting table in [INSTALL.md](../../INSTALL.md) and §1-3 of [`bringup`](../research/gdemu60-bringup.md).
- **フラッシュの設定を手で書かないでください。** とくに `0x5A00000B` は「セキュリティ（ロック）を立てる」命令で、書くともう一度 ERASE が要ります。 / **Never write the flash settings by hand.** In particular `0x5A00000B` sets the security (lock) bit and you would have to ERASE again.
- OpenOCD は 6.0 では使いません（正しい設定に切り替えないため）。 / Do not use OpenOCD on the 6.0 (it does not flip that setting).
- ファームウェアが動いている間、Pico の USB が固まることがあります。その場合は Pico を抜き、Dreamcast の電源を入れ直してから、Pico をつなぎ直してください。 / While the firmware runs, the Pico's USB can hang. Unplug the Pico, power-cycle the Dreamcast, then plug the Pico in again.

## 8. SD カードを用意する / Preparing the SD card

カードを **FAT32**（MBR、パーティション 1 つ）でフォーマットし、次のように置きます。
Format the card as **FAT32** (MBR, one partition) and lay it out like this:

```
(SD のルート / card root)
  NETGD.BIT      FPGA ビットストリーム（§3）/ the FPGA bitstream (§3)
  NETGD.OGF      （任意）ファームウェアの更新ファイル（§4 の 3）/ (optional) firmware update file (§4, step 3)
  GDEMU.ini      （任意）設定ファイル / (optional) settings file
  01/            電源を入れると最初に起動するもの。GDmenu など / the first thing booted at power-on, e.g. GDmenu
  02/ 03/ ...    ゲーム。フォルダごとに .gdi（無ければ .cdi か .cue）を 1 つ / games: one .gdi (else .cdi or .cue) per folder
```

- 番号は **2〜4 桁の数字**（`01`〜`9999`）です。 / Folder names are **2-4 digit numbers** (`01`-`9999`).
- GDmenu、IP.BIN、ゲームのデータは**自分で用意**します。 / You **supply** GDmenu, IP.BIN and the game data yourself.
- `GDEMU.ini` の書き方、イメージの形式、ボタンの使い方は [使い方](usage.md) にあります。 / `GDEMU.ini`, image formats and the button are in the [usage guide](usage.md).
- **Releases の `netgd-sd.zip` を使う場合：** zip の中身をカードのルートに展開すると、`NETGD.BIT`、`GDEMU.ini`（`reset_goto = 2`）、フォルダ `02`（DC TOOLBOX）が入ります。このカードでは電源投入とリセットで `02` の DC TOOLBOX が起動するので、ゲームは `03` 以降に入れます。GDmenu を使う場合は `01` に入れます（`01` が空のカードは実機で未確認です）。 / **With `netgd-sd.zip` from Releases:** extracting it to the card root gives `NETGD.BIT`, `GDEMU.ini` (`reset_goto = 2`) and folder `02` (DC TOOLBOX). Such a card boots DC TOOLBOX in `02` at power-on and reset, so games go in `03` and up. If you use GDmenu, put it in `01` (a card with an empty `01` is not verified on hardware).

## 9. 初めての電源投入 / First power-on

1. 基板に SD カードを入れ、プローブの配線を外す（または外に出したままにする）。 / Insert the SD card; remove the probe wires (or leave them routed out).
2. Dreamcast の電源を入れます。 / Power the Dreamcast on.
3. 基板は SD カードを読み、`NETGD.BIT` を FPGA に読み込み、フォルダ `01` を出します。GDmenu が起動すれば成功です。操作や Start の押下は要りません。 / The board reads the SD card, loads `NETGD.BIT` into the FPGA and presents folder `01`. If GDmenu comes up, it worked; no arming or Start press is needed.
   `netgd-sd.zip` のカード（`reset_goto = 2`）では、GDmenu ではなく `02` の DC TOOLBOX が出れば成功です。 / With a `netgd-sd.zip` card (`reset_goto = 2`), DC TOOLBOX from `02` comes up instead of GDmenu.

### 逃げ道（ドライブを動かさない）/ Escapes (drive stays off)

次のとき、基板は何も駆動せず、Dreamcast は「ディスクなし」の状態になります。これは SWD で直すための安全装置です。
In these cases the board drives nothing and the Dreamcast sees no disc. This is a safety net so you can still repair the board over SWD:

- **基板のボタンを押したまま電源を入れた。** SWD を使いたいときはこれを使います。 / **The board button is held at power-on.** Use this when you need SWD.
- `NETGD.BIT` が無い、または期待したファイルと違う。 / `NETGD.BIT` is missing or is not the expected file.
- SD カードが読めない、FAT32 でない、起動するフォルダにイメージが無い、トラックのファイルが無い。 / The card cannot be read, is not FAT32, the boot folder has no usable image, or a track file is missing.
- 前回の動作が異常終了した。この場合は電源を完全に切るまで逃げ続けます。 / The last run ended abnormally; the board keeps escaping until the power is fully cut.

## 10. うまくいかないとき / Troubleshooting

| 症状 / Symptom | 考えられる原因 / Likely cause |
|---|---|
| `probe-rs` が「ターゲットが応答しない」「ロックされている」 / "target not responding / locked" | 純正ファームの状態（§6）、または Dreamcast の電源が切れている、SWDIO と SWCLK の取り違え、GND の未接続 / Stock firmware (§6), or the Dreamcast is off, SWDIO and SWCLK swapped, or GND not connected |
| プローブが 1 つも見えない / No probe listed | Pico が BOOTSEL のまま、または USB の権限（Linux の udev ルール）/ The Pico is still in BOOTSEL mode, or USB permissions (udev rules on Linux) |
| 「プローブのファームウェアが古い」 / "firmware on the probe is outdated" | 古い `picoprobe` が入っている。`debugprobe` 2.2.0 以上にする / The old `picoprobe` is installed; use `debugprobe` 2.2.0 or newer |
| 書き込めたのに起動のたびに空になる / Flash is blank after every power-cycle | ERASE の線がパッドに付いたまま（§6）/ The ERASE wire is still on the pad (§6) |
| 書き込めたがファームウェアが動かない / Written but the firmware never runs | 起動の設定（GPNVM1）が 0 のまま。`probe-rs download` を使ったか確かめる。OpenOCD は使わない / The boot setting (GPNVM1) is still 0; make sure you used `probe-rs download`, not OpenOCD |
| 「Timeout while attaching to target under reset」 / "Timeout while attaching under reset" | NRST を配線していないのに `--connect-under-reset` を付けた。外す / `--connect-under-reset` without NRST wired; drop the flag |
| SD の読みが止まる / SD reads hang | Pico の USB から給電している。Dreamcast から給電する / The board is powered from the Pico's USB; power it from the Dreamcast |
| Dreamcast で「ディスクなし」のまま / The Dreamcast shows no disc | 逃げ道（§9）。`NETGD.BIT` の長さと CRC-32（§3）、SD の FAT32、フォルダ `01`、ボタンを押していないか、を確かめる / An escape (§9): check `NETGD.BIT`'s size and CRC-32 (§3), FAT32, folder `01`, and that the button is not held |
| 書き込み後に Pico の USB が固まる / The Pico's USB hangs after flashing | Pico を抜き、Dreamcast の電源を入れ直してからつなぎ直す / Unplug the Pico, power-cycle the Dreamcast, plug it in again |

さらに詳しいトラブルシューティング表は [`INSTALL.md`](../../INSTALL.md) の §11 にあります。
A longer table is in §11 of [`INSTALL.md`](../../INSTALL.md).

## 11. あとの更新 / Updating later

常駐部を入れてあれば（§4 のおすすめの形）、2 回目からは SWD は要りません。**常駐部そのものだけは、SWD でしか書き換えられません。**
With the resident installed (the recommended layout of §4) later updates need no SWD. **Only the resident itself can be rewritten over SWD.**

### SD カードから / From the SD card

1. 新しいファームウェアをビルドし、`NETGD.OGF` を作ります（§4 の 3）。 / Build the new firmware and make `NETGD.OGF` (§4, step 3).
2. その `NETGD.OGF` を SD カードのルートに置き（古いものは上書き）、Dreamcast の電源を入れます。 / Put that `NETGD.OGF` in the card root (overwriting the old one) and power on.
3. 今入っているものと違うファイルだと、数秒で自動的に書き換えて起動します。同じファイルなら何もしません。壊れたファイルは書かずに断り、二度と頼みません。書き込み中に電源が切れても、次の電源投入で書き直します。 / If it differs from what is installed, the board rewrites itself in a few seconds and boots. The same file is left alone. A broken file is refused and not asked for again, and a power cut while writing is repaired at the next power-on.
4. 本体が起動しなくなっても、正しい `NETGD.OGF` が SD にあれば、基板のボタンを押したまま電源を入れると常駐部が直接書き直します（予備の手段）。 / If the application no longer starts, a good `NETGD.OGF` on the card plus holding the button at power-on makes the resident write it directly (fallback).

### BBA から / Over the BBA

SD カードを抜かずに、PC からブロードバンドアダプタ経由で更新できます。Dreamcast で `dcload-ip` を動かし、`tools/netgd-ogfput`（Dreamcast 側のプログラム）で PC の `NETGD.OGF` を送ります。または [パソコンソフト](pc-software.md) の「ファームウェア更新」の窓から行います。
You can update from the PC through the Broadband Adapter without removing the card: run `dcload-ip` on the Dreamcast and send the PC's `NETGD.OGF` with `tools/netgd-ogfput` (a Dreamcast program), or use the "Firmware update" dialog described in the [PC software guide](pc-software.md).

- 最初の 1 回は、**「詰めた」`NETGD.OGF`（114,688 バイト固定）** を PC で SD のルートに置いて電源を入れ、入れておく必要があります。作り方は `--fill` を付けます。 / The first time, put a **"filled" `NETGD.OGF` (always 114,688 bytes)** in the card root from a PC and power on. Make it by adding `--fill`:
  ```sh
  python tools/fwimage/fwimage.py --layout 16k build --elf app.elf --target 2e --format 3 --fill -o NETGD.OGF
  ```
- 以後は BBA でそのファイルの中身を上書きします。書き込んだあと、Dreamcast の画面で A か START を長押しすると、その場で常駐部が書き込みます（約 3 秒）。B なら次の電源投入で入ります。 / From then on the BBA overwrites that file's contents. After the write, hold A or START on the Dreamcast's confirmation screen to install now (about 3 s); B installs at the next power-on.
- 実機確認：コマンドラインの `netgd-ogfput` は実機で確認済みです（2026-12-04）。GUI のファームウェア更新の窓は、実機では「同じ版なので何もしない」場合だけ確かめました（2026-12-09、LOG R245）。新しい版をこの窓から書き込むところは未確認です。 / Verified on hardware: the command-line `netgd-ogfput` (2026-12-04). The GUI's firmware dialog was checked on hardware only in the "same version, nothing to do" case (2026-12-09, LOG R245); writing a new version from it is not verified.
- 詳しくは [README の §7](../../README.md#7-bba-からの更新--updating-over-the-bba) と [`tools/netgd-ogfput/README_ja.md`](../../tools/netgd-ogfput/README_ja.md)（日本語）。 / Details: [README §7](../../README.md#7-bba-からの更新--updating-over-the-bba) and [`tools/netgd-ogfput/README_ja.md`](../../tools/netgd-ogfput/README_ja.md) (Japanese).

### 元に戻す（常駐部なしの形へ）/ Going back to the plain layout

常駐部なしのビルド（機能 `b4` のみ）を SWD で書きます。
Flash the plain build (feature `b4` only) over SWD.
