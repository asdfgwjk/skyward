//! The notification text in the two Chinese languages.
//!
//! Most prompts are already written in the chosen language. The browser,
//! files, installer and system tools can still hand an English cause to a
//! Chinese prompt, so this layer keeps the Chinese head and replaces an
//! English error tail with a Chinese reason. A notification that is wholly
//! English is given a reason in Chinese as well. The English and other
//! language interfaces are untouched.

use super::*;

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}')
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(is_cjk)
}

fn has_latin(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_alphabetic())
}

fn has_error_marker(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "error",
        "failed",
        "failure",
        "fail",
        "denied",
        "refused",
        "busy",
        "timeout",
        "timed out",
        "not found",
        "not running",
        "no such",
        "no space",
        "read-only",
        "readonly",
        "permission",
        "not permitted",
        "unable",
        "cannot",
        "can't",
        "can’t",
        "could not",
        "couldn't",
        "couldn’t",
        "does not",
        "not ",
        "invalid",
        "corrupt",
        "panic",
        "exception",
        "unavailable",
        "forbidden",
        "exceeded",
        "fatal",
        "aborted",
        "interrupted",
        "cancel",
        "reset",
        "broken pipe",
        "too many",
        "out of memory",
        "allocate",
        "unreachable",
        "offline",
        "disconnected",
        "handshake",
        "certificate",
        "ssl",
        "tls",
        "missing",
        "mismatch",
        "os error",
        "blocked",
        "can’t be shown",
        "can't be shown",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

fn is_error_head(head: &str) -> bool {
    [
        "失败",
        "失敗",
        "错误",
        "錯誤",
        "无法",
        "無法",
        "不能",
        "不可",
        "异常",
        "異常",
        "不足",
        "超时",
        "逾時",
        "拒绝",
        "拒絕",
        "异常",
        "異常",
        "故障",
        "崩溃",
        "崩潰",
        "问题",
        "問題",
        "找不到",
        "未找到",
        "未完成",
        "未写入",
        "未寫入",
        "未成功",
        "出错",
        "出錯",
    ]
    .iter()
    .any(|word| head.contains(word))
}

fn reason(lang: Lang, original: &str) -> String {
    let lower = original.to_ascii_lowercase();
    let (hans, hant) = if lower.contains("no space") || lower.contains("disk quota") {
        ("空间不足", "空間不足")
    } else if lower.contains("read-only") || lower.contains("readonly") {
        ("文件系统只读", "檔案系統唯讀")
    } else if lower.contains("permission") || lower.contains("denied") || lower.contains("not permitted") {
        ("权限不足", "權限不足")
    } else if lower.contains("no such") {
        ("文件或目录不存在", "檔案或目錄不存在")
    } else if lower.contains("not found") || lower.contains("missing") {
        ("找不到文件或目录", "找不到檔案或目錄")
    } else if lower.contains("timed out") || lower.contains("timeout") {
        ("请求超时", "請求逾時")
    } else if lower.contains("certificate") || lower.contains("ssl") || lower.contains("tls") || lower.contains("handshake") {
        ("安全证书错误", "安全憑證錯誤")
    } else if lower.contains("cancel") {
        ("已取消", "已取消")
    } else if lower.contains("busy") {
        ("设备或资源忙", "裝置或資源忙碌")
    } else if lower.contains("invalid") {
        ("参数无效", "參數無效")
    } else if lower.contains("input/output") || lower.contains("i/o error") {
        ("输入输出错误", "輸入輸出錯誤")
    } else if lower.contains("no such device") {
        ("设备不存在", "裝置不存在")
    } else if lower.contains("out of memory") || lower.contains("allocate memory") {
        ("内存不足", "記憶體不足")
    } else if lower.contains("connection")
        || lower.contains("network")
        || lower.contains("dns")
        || lower.contains("server")
        || lower.contains("host")
        || lower.contains("reach")
        || lower.contains("refused")
        || lower.contains("unreachable")
        || lower.contains("reset by peer")
        || lower.contains("offline")
    {
        ("网络连接失败", "網路連線失敗")
    } else if lower.contains("http") {
        ("服务器返回错误", "伺服器回傳錯誤")
    } else if lower.contains("keymint") {
        ("KeyMint 未运行", "KeyMint 未執行")
    } else if lower.contains("forbidden") || lower.contains("exceeded") {
        ("请求被拒绝", "請求被拒絕")
    } else if lower.contains("not running")
        || lower.contains("does not")
        || lower.contains("failed")
        || lower.contains("failure")
        || lower.contains("error")
        || lower.contains("unable")
        || lower.contains("cannot")
        || lower.contains("could not")
        || lower.contains("interrupted")
        || lower.contains("aborted")
        || lower.contains("fatal")
        || lower.contains("exception")
        || lower.contains("panic")
        || lower.contains("corrupt")
        || lower.contains("unavailable")
        || lower.contains("too many")
        || lower.contains("broken pipe")
        || lower.contains("blocked")
    {
        ("操作失败", "操作失敗")
    } else {
        ("未知错误", "未知錯誤")
    };
    match lang {
        Lang::Hans => hans.to_string(),
        Lang::Hant => hant.to_string(),
        _ => original.to_string(),
    }
}

/// Rewrite `text` for the Chinese notification list and banner.
pub(super) fn localize(lang: Lang, text: &str) -> String {
    if !matches!(lang, Lang::Hans | Lang::Hant) || text.is_empty() {
        return text.to_string();
    }
    if !has_latin(text) {
        return text.to_string();
    }
    if !has_cjk(text) {
        return reason(lang, text);
    }
    // Keep the Chinese head and replace an English error tail after the
    // first Chinese sentence delimiter whose remainder is English and
    // carries an error. A filename in a normal prompt is left alone.
    for (at, c) in text.char_indices() {
        if !matches!(c, '：' | '。' | '，' | '；' | '、' | '？' | '！') {
            continue;
        }
        let tail = &text[at + c.len_utf8()..];
        if has_latin(tail)
            && !has_cjk(tail)
            && has_error_marker(tail)
            && (is_error_head(text[..at].trim_end()) || tail.chars().any(char::is_whitespace))
        {
            let head = text[..at].trim_end();
            return format!("{}：{}", head, reason(lang, tail));
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_errors_inside_a_chinese_notice_become_chinese() {
        assert_eq!(
            localize(Lang::Hans, "读取失败：open /sdcard/a.bin: Permission denied (os error 13)"),
            "读取失败：权限不足"
        );
        assert_eq!(localize(Lang::Hans, "截图保存失败：No space left on device"), "截图保存失败：空间不足");
        assert_eq!(
            localize(Lang::Hans, "检查更新失败，当前无线网络无法访问互联网：could not reach example.org"),
            "检查更新失败，当前无线网络无法访问互联网：网络连接失败"
        );
        assert_eq!(
            localize(Lang::Hant, "讀取失敗：open /sdcard/a.bin: Permission denied"),
            "讀取失敗：權限不足"
        );
    }

    #[test]
    fn english_only_errors_are_chinese_and_english_interface_is_untouched() {
        assert_eq!(localize(Lang::Hans, "Load request cancelled"), "已取消");
        assert_eq!(localize(Lang::Hans, "Permission denied (os error 13)"), "权限不足");
        assert_eq!(localize(Lang::En, "Permission denied (os error 13)"), "Permission denied (os error 13)");
        assert_eq!(localize(Lang::Hans, "已保存 xiaohongshu.apk"), "已保存 xiaohongshu.apk");
    }
}
