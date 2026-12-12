# -*- coding: utf-8 -*-
"""User-facing messages: Japanese by default, English with NETGD_LANG=en or --lang en."""

import os

_lang = None


def set_lang(lang):
    global _lang
    _lang = lang if lang in ("ja", "en") else None


def lang():
    if _lang:
        return _lang
    env = (os.environ.get("NETGD_LANG") or "").lower()
    return "en" if env.startswith("en") else "ja"


M = {
    "connect_fail": ("%(host)s の netgd-mgr につながりません。Dreamcast で netgd-mgr が動いているか、BBA のケーブルと IP を確かめてください（`netgd start` で dcload から起動できます）",
                     "cannot reach netgd-mgr at %(host)s. Is netgd-mgr running on the Dreamcast? Check the BBA cable and IP (`netgd start` launches it under dcload)"),
    "already_running": ("netgd-mgr は動いています（%(mode)s、版 %(version)s）", "netgd-mgr is running (%(mode)s, version %(version)s)"),
    "started": ("dc-tool-ip で netgd-mgr を起動しました（pid %(pid)s、/pc/ = %(drive)s、ログ %(log)s）",
                "started netgd-mgr with dc-tool-ip (pid %(pid)s, /pc/ = %(drive)s, log %(log)s)"),
    "approve": ("Dreamcast の画面を確認して A で許可してください（B で拒否）：%(prompt)s",
                "Check the Dreamcast screen and press A to allow (B refuses): %(prompt)s"),
    "confirm_rm": ("%(path)s を削除します%(rec)s。よろしいですか？ [y/N] ", "Delete %(path)s%(rec)s? [y/N] "),
    "confirm_rec": ("（中身ごと）", " (with everything inside)"),
    "cancelled": ("中止しました", "cancelled"),
    "deleted": ("削除しました：%(path)s（ファイル %(files)d、フォルダ %(dirs)d）", "deleted %(path)s (%(files)d files, %(dirs)d folders)"),
    "renamed": ("名前を変えました：%(src)s → %(dst)s", "renamed %(src)s -> %(dst)s"),
    "mkdir": ("フォルダを作りました：%(path)s", "created %(path)s"),
    "put_done": ("書き込みました：%(path)s（%(size)s、CRC32 %(crc)s）", "wrote %(path)s (%(size)s, CRC32 %(crc)s)"),
    "get_done": ("取得しました：%(local)s（%(size)s）", "saved %(local)s (%(size)s)"),
    "verify_ok": ("検証 OK：%(path)s", "verify OK: %(path)s"),
    "verify_ng": ("検証で不一致があります：%(path)s", "verify FAILED: %(path)s"),
    "send_plan": ("送信：%(folder)s へ %(files)d ファイル、%(size)s（経路 %(via)s、/pc/ から %(pc_files)d ファイル）%(resume)s",
                  "send: %(files)d files, %(size)s to %(folder)s (via %(via)s, %(pc_files)d files from /pc/)%(resume)s"),
    "resume_note": ("（途中から再開）", " (resuming)"),
    "convert": ("%(image)s を PC 上で %(to)s に変換しています（%(tmp)s）…",
                "converting %(image)s to %(to)s on the PC (%(tmp)s)..."),
    "convert_done": ("変換しました：%(outdir)s（%(kind)s：%(files)s、タイトル %(title)s）。このフォルダの中身を SD カードの番号フォルダにコピーしてください",
                     "converted into %(outdir)s (%(kind)s: %(files)s, title %(title)s). Copy the files into a numbered folder on the SD card"),
    "rearm": ("SD 書き込みセッションが切れていたので ARM し直して再開します", "the SD write session was lost: re-arming and resuming"),
    "pull": ("Dreamcast が /pc/ から読んでいます：%(name)s", "the Dreamcast is reading from /pc/: %(name)s"),
    "commit": ("検証して確定しています…", "verifying and committing..."),
    "send_done": ("完了：%(folder)s（%(size)s、%(sec)s 秒）。終わったら `netgd end` で終了し、Dreamcast をリセットしてください",
                  "done: %(folder)s (%(size)s, %(sec)s s). When finished run `netgd end` and reset the Dreamcast"),
    "send_incomplete": ("途中で止まりました。同じコマンドをもう一度実行すると続きから再開します", "stopped before the end: run the same command again to resume"),
    "ended": ("セッションを終了しました。%(reset)s", "session ended. %(reset)s"),
    "reset_now": ("Dreamcast をリセットしてください（GDEMU がカードを読み直します）", "Reset the Dreamcast (GDEMU reads the card again)"),
    "no_reset": ("SD には書いていません", "nothing was written to the SD card"),
    "armed": ("SD 書き込みセッションを始めました（残り %(left)s 秒）", "SD write session armed (%(left)s s left)"),
    "df": ("空き %(free)s ／ 全体 %(total)s（クラスタ %(cluster)s）%(est)s", "free %(free)s of %(total)s (cluster %(cluster)s)%(est)s"),
    "df_est": ("（見積もり）", " (estimate)"),
    "vmu_backup": ("%(slot)s：%(path)s%(same)s", "%(slot)s: %(path)s%(same)s"),
    "vmu_same": ("（前回と同じ中身なので新しく保存していません）", " (same as the last backup: nothing new written)"),
    "vmu_written": ("%(slot)s に書き込みました（書く前のバックアップ：%(backup)s）", "wrote %(slot)s (backup before the write: %(backup)s)"),
    "vmu_deleted": ("%(slot)s から %(name)s を削除しました（バックアップ：%(backup)s）", "deleted %(name)s from %(slot)s (backup: %(backup)s)"),
    "vmu_copied": ("%(src)s から %(dst)s へ %(copied)d 個コピーしました（コピー禁止で飛ばしたもの %(skipped)d 個、書く前のバックアップ：%(backup)s）",
                   "copied %(copied)d file(s) %(src)s -> %(dst)s (%(skipped)d copy-protected skipped; backup before the write: %(backup)s)"),
    "vmu_none": ("VMU が見つかりません", "no VMU found"),
    "saved": ("保存しました：%(path)s", "saved %(path)s"),
    "mgr_installed": ("netgd-mgr を %(folder)s に入れ、自身のフォルダの目印（NETGD-MGR.TAG）を付けました。`netgd end` で終了して Dreamcast をリセットすると GDmenu から起動できます",
                      "netgd-mgr is in %(folder)s and marked as its own folder (NETGD-MGR.TAG). Run `netgd end`, reset the Dreamcast and start it from GDmenu"),
    "mgr_already": ("%(folder)s には既に目印（NETGD-MGR.TAG）があります。何も変えていません",
                    "%(folder)s is marked (NETGD-MGR.TAG) already: nothing changed"),
    "mgr_untagged": ("%(folder)s の目印（NETGD-MGR.TAG）を外しました。普通のフォルダとして消したり書き換えたりできます",
                     "removed the mark (NETGD-MGR.TAG) from %(folder)s: it is an ordinary folder now"),
    "mgr_no_tag": ("%(folder)s に目印（NETGD-MGR.TAG）はありません", "%(folder)s has no mark (NETGD-MGR.TAG)"),
    "error": ("エラー：%(msg)s", "error: %(msg)s"),
}

E = {
    "bad_request": ("要求が不正です", "bad request"),
    "bad_param": ("引数の値が不正です", "bad parameter"),
    "bad_path": ("パスが不正です（ASCII だけ、先頭は /、.. は使えません）", "bad path (ASCII only, starts with /, no ..)"),
    "bad_name": ("VMU のファイル名が不正です", "bad VMU file name"),
    "bad_manifest": ("マニフェストが不正です", "bad manifest"),
    "protected": ("保護されています（%(reason)s）。変更できません", "protected (%(reason)s): cannot be changed"),
    "readonly": ("読み取り専用です。書き換えるには --force を付け、Dreamcast で A を押してください", "read-only: use --force and press A on the Dreamcast"),
    "denied": ("Dreamcast で拒否されました（B）", "refused on the Dreamcast (B)"),
    "expired": ("Dreamcast で許可されないまま時間切れになりました", "the Dreamcast approval timed out"),
    "copy_protected": ("コピー禁止のセーブは VMU から VMU へコピーできません", "copy-protected saves cannot be copied VMU to VMU"),
    "not_found": ("見つかりません", "not found"),
    "no_vmu": ("そのスロットに VMU がありません", "no VMU in that slot"),
    "exists": ("既にあります（上書きするなら --overwrite）", "already exists (use --overwrite)"),
    "not_empty": ("フォルダが空ではありません（中身ごと消すなら -r）", "the folder is not empty (use -r)"),
    "not_a_dir": ("フォルダではありません", "not a folder"),
    "is_a_dir": ("フォルダです", "is a folder"),
    "busy": ("Dreamcast が別の処理の途中です", "the Dreamcast is busy with another operation"),
    "rearm_needed": ("SD 書き込みセッションが切れました（`netgd arm` で ARM し直してください）", "the SD write session was lost (run `netgd arm` to arm it again)"),
    "session_ended": ("セッションは終了しています（続けるには `netgd arm`）", "the session has ended (run `netgd arm` to start again)"),
    "offset_mismatch": ("転送位置が合いません", "transfer offset mismatch"),
    "job_state": ("ジョブの状態が合いません", "wrong job state"),
    "no_dcload": ("dcload の下で動いていないので /pc/ は使えません（--via http）", "not running under dcload: /pc/ is not available (use --via http)"),
    "fragmented": ("連続した空き領域がありません（--allow-fragmented で続行できます）", "no contiguous free space (--allow-fragmented to go on)"),
    "game_exists": ("VMU にミニゲームが既にあります", "the VMU already has a mini game"),
    "etag_mismatch": ("VMU の中身が変わっています（差し替えられた？）。もう一度やり直してください", "the VMU changed (swapped?): try again"),
    "if_match_required": ("If-Match が必要です", "If-Match required"),
    "too_large": ("大きすぎます", "too large"),
    "crc_mismatch": ("転送中にデータが化けました（CRC 不一致）", "data corrupted in transfer (CRC mismatch)"),
    "file_crc_mismatch": ("ファイル全体の CRC が合いません", "whole-file CRC mismatch"),
    "verify_mismatch": ("読み戻しの CRC が合いません", "read-back CRC mismatch"),
    "io_error": ("SD / VMU の読み書きに失敗しました", "SD / VMU I/O error"),
    "no_sdw": ("SD 書き込みセッションを始められません（SD への書き込みには NetGD b4 以降の SDW 付きのファームが必要です）",
               "cannot start the SD write session (SD writes need NetGD b4 or later with SDW)"),
    "leaving": ("Dreamcast が DC Toolbox のメニューに戻るところです（netgd-mgr を起動し直してから、もう一度やり直してください）",
                "the Dreamcast is going back to the DC Toolbox menu (start netgd-mgr again, then retry)"),
    "length_required": ("Content-Length が必要です", "Content-Length required"),
    "forbidden": ("Dreamcast に断られました", "refused by the Dreamcast"),
    "method_not_allowed": ("このパスには使えない要求です", "method not allowed for this path"),
    "internal": ("Dreamcast の中でエラーが起きました（メモリ不足など）", "internal error on the Dreamcast (out of memory ...)"),
    "arm_failed": ("SD 書き込みセッションを開始できません", "cannot start the SD write session"),
    "vmu_unreadable": ("VMU を読めません", "cannot read the VMU"),
    "no_space": ("SD カードの空きが足りません", "not enough free space on the SD card"),
    "vmu_full": ("VMU の空きが足りません", "not enough free blocks on the VMU"),
    "src_io": ("/pc/ からの読み込みに失敗しました", "reading from /pc/ failed"),
    "stopped": ("中止されました", "stopped"),
    "timeout": ("時間切れです", "timed out"),
    "no_dc": ("Dreamcast が ping に答えません（電源、BBA のケーブル、dcload-ip の画面を確かめてください）", "the Dreamcast does not answer a ping (power, BBA cable, dcload-ip screen)"),
    "no_dc_tool": ("dc-tool-ip が見つかりません（DC_TOOL_IP か DREAMSDK_HOME を設定）", "dc-tool-ip not found (set DC_TOOL_IP or DREAMSDK_HOME)"),
    "not_mgr": ("netgd-mgr だけが入ったフォルダではないので、目印（NETGD-MGR.TAG）は付けられません（netgd-mgr の CDI が 1 つと name.txt だけにしてください）",
                "not a folder that holds netgd-mgr alone: it cannot be marked (NETGD-MGR.TAG); keep only the netgd-mgr CDI and name.txt in it"),
    "no_cdi": ("netgd-mgr.cdi が見つかりません（引数で渡すか NETGD_MGR_CDI を設定。tools/netgd-mgr の build.ps1 -Cdi で作れます）",
               "netgd-mgr.cdi not found (pass it, or set NETGD_MGR_CDI; tools/netgd-mgr build.ps1 -Cdi makes it)"),
    "no_elf": ("netgd-mgr.elf が見つかりません（NETGD_MGR_ELF を設定）", "netgd-mgr.elf not found (set NETGD_MGR_ELF)"),
    "exited": ("dc-tool-ip が終了しました（ログを確認してください）", "dc-tool-ip exited (see the log)"),
    "bad_host": ("Dreamcast のアドレスが正しくありません（例: 192.168.10.2）", "not a valid Dreamcast address (example: 192.168.10.2)"),
}

REASONS = {
    "root": ("ルート", "root"), "system_file": ("NetGD のファーム／ビットストリーム", "NetGD firmware / bitstream"),
    "menu": ("メニュー（01）", "menu folder 01"), "mounted": ("マウント中のイメージ", "mounted image"),
    "self": ("netgd-mgr 自身のフォルダ", "netgd-mgr's own folder"), "ancestor": ("保護されたものを含むフォルダ", "contains a protected item"),
    "tag": ("目印 NETGD-MGR.TAG は `netgd install-mgr` でだけ作れます", "NETGD-MGR.TAG is made by `netgd install-mgr` only"),
    "alias": ("8.3 の別名", "8.3 alias"), "self_unknown": ("NETGD-MGR.TAG のあるフォルダが多すぎます", "too many folders hold NETGD-MGR.TAG"),
}


def t(key, **kw):
    ja, en = M[key]
    s = en if lang() == "en" else ja
    return s % kw if kw else s


# codes whose text leads with the Dreamcast's own message: it says what really happened ("not NetGD (52 00)",
# "no answer to 52 00", "the G1 bus protection is still on", ...), the localized text after it is only the hint
DC_FIRST = frozenset(("no_sdw",))


def describe_error(code, message="", body=None):
    """Localized one-line text for an API error code (falls back to the DC's English message).
    For DC_FIRST codes the DC's message (`message`, else body["message"]) comes first."""
    if code in DC_FIRST:
        ja, en = E[code]
        s = en if lang() == "en" else ja
        dc = message or (body or {}).get("message") or ""
        return ("%s: %s" if lang() == "en" else "%s：%s") % (dc, s) if dc else s
    if code in E:
        ja, en = E[code]
        s = en if lang() == "en" else ja
        if "%(reason)s" in s:
            r = (body or {}).get("reason", "")
            rr = REASONS.get(r)
            s = s % {"reason": (rr[1] if lang() == "en" else rr[0]) if rr else r}
        path = (body or {}).get("path")
        return "%s%s" % (s, (": " + path) if path else "") + (" [%s]" % message if message and lang() == "en" else "")
    return message or code or "?"


def human(n):
    n = float(n)
    for unit in ("B", "KiB", "MiB", "GiB"):
        if n < 1024 or unit == "GiB":
            return ("%d B" % n) if unit == "B" else "%.1f %s" % (n, unit)
        n /= 1024.0
