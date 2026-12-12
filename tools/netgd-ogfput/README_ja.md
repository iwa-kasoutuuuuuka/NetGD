# netgd-ogfput：BBA 経由のファーム更新（GDEMU 6.0 の b4、LOG R212）

**実機（GDEMU 6.0）の状況**（`docs/research/LOG.md`）：
- 確認済み（R212、試験 P4）：INFO、BBA での書き込みと照合（`NETGD.OGF` がバイト一致、他のファイルとディレクトリは不変、chkdsk 問題なし）、B で適用しない → 次の電源投入で入る、A で APPLY → 「Installed」、書き込みの途中の電源断（試験ビルドで停止）のあと書き直して完了。
- その後の版の入れ替えにも使用（R214 の b7v13、R218 の b7v14、R245 の rstgrace ほか）。
- 未確認：常駐部がフラッシュを書いている最中の電源断をこの道で起こすこと（R212 の P4-5 は間に合わず。常駐部の道は R211 T5 で確認）。

ほかにホスト試験（模擬ドライブ・電源断の模擬）と DreamSDK でのビルド。
設計は `docs/research/ag16k-b8-bba-update-plan.md`。ドライブ側は `mcu/netgd/src/b4_ogf.rs`、規則と試験は `common/psload/src/b8ogf.rs`。

dcload-ip で走らせる Dreamcast のプログラム。PC の `/pc/…/NETGD.OGF` を読み、**SD に前もって置いてある同じ大きさの `NETGD.OGF` の中身だけ**を書き換える。
MCU は FAT・ディレクトリ・MBR には書かない。書くのは起動時の検査（`b4_card.rs` `ogf_check`）が割り出したそのファイルの範囲の中のセクタだけ。
書いたあと Dreamcast の画面で A か START を長押しすると APPLY：b4 がカードのファイルをもう一度検査し、R211 の要求（GPBR0 + リセット）で常駐部が書き込む。

## 準備（PC で 1 回だけ）

```
# 6.0 用のアプリを「詰めた」イメージにする（114,688 バイト固定。アプリの後ろを 0xFF で埋め、記述子と末尾 CRC を付け直す）
python tools/fwimage/fwimage.py --layout 16k build --elf <b4,resident の ELF> --target 2e --format 3 --fill -o NETGD.OGF
#   既存の .ogf からなら:  python tools/fwimage/fwimage.py --layout 16k fill old.ogf -o NETGD.OGF
```

- この `NETGD.OGF` を **PC で SD のルートにコピーする**（最初の 1 回。カードを差して起動すると b4 が違うアプリとみなして常駐部が入れる）。以後は BBA で同じ大きさのファイルを上書きする。
- ファイルの後ろに詰め物を足す方式は使えない：常駐部は最後のイメージの後ろをヘッダとして読み、BadHeader で断る（`mcu/bootcore/tests/layout16k.rs` `padding_after_the_image_is_refused`）。

## ビルド

```
# DreamSDK のシェル（KOS_BASE が通っていること）
make                                   # netgd-ogfput.elf、/pc/NETGD.OGF を読む
make OGF_PATH=/pc/work/x/NETGD.OGF     # 別の場所（dc-tool-ip の /pc/ から見た道、空白なし）
# PowerShell から（netgd-fwupd と同じ形）
.\build.ps1 -BbaTools <Dreamcast-Dev-Tools-for-BBA> -Image <filled NETGD.OGF>
# ホスト試験（gcc のみ）
sh test/run_tests.sh
```

## 流れ

1. `52 00`：ファームの語が NetGD の 5.20.0 でなければ終わり（純正 GDEMU には `E0` を 1 つも送らない）。
2. `E0 03` VERSION：`OGDM` で機能ビット `0x10`（BBA 更新）があること。本体ファーム（機能 0x07）や `NETGD_B4_OGFW=0` の b4 は断る。
3. `E0 0A` INFO：カードの `NETGD.OGF` の大きさ・状態・今のアプリの長さと末尾語。
4. ファイルの検査（`fwcore.c` を 16 KB 配置で：形式 3、2E のアプリ 1 個、イメージがファイルいっぱい、カードのファイルと同じ大きさ）。今のアプリと同じなら何もしない。
5. `E0 0B` OPEN（カードの差し替え検査）→ セクタ 0 をゼロで書く（ヘッダ無効）→ セクタ 1..n-1 → `E0 0D` VERIFY（ドライブがカードから読み直して CRC）→ セクタ 0 に本物のヘッダ → INFO で Committed。
6. 確認画面：A か START を 0.5 秒長押しで APPLY、B で今はしない（次の電源投入で b4 が入れる）。
7. `E0 0E` APPLY → ドライブが再起動 → 常駐部が書き込み → 新しい b4 が INFO に新しい長さ・末尾語で答えれば完了（最大 60 秒待つ）。

途中で失敗・電源断があっても、カードのファイルは「元のまま」「ヘッダが無効（誰も入れない）」「新しいものが完全」のどれか。もう一度走らせれば最後まで進む（試験 `test_power_cuts`）。

## データの送り方（`src/ata_kos.c`）

WRITE の 512 バイトは 1 つの DRQ ブロック。ドライブは PIO 書き込みのフロー制御（スロット 19 bit 2）を入れ、32 語の FIFO に空きがある間だけ DRQ を見せる。
そのためプログラムは **1 語ごとに Alt Status の DRQ を見てから**書く。この経路（プライマリでの書き込みフロー制御）は実機で確認済み（R212：224 セクタを書いて照合）。
