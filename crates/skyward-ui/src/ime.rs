//! A small pinyin input method: the syllables typed, and the words a small
//! dictionary offers for them.

/// The dictionary, pinyin first and the word it writes: the words the
/// recovery's own pages use, and those a search for them would be typed as.
const WORDS: &[(&str, &str)] = &[
    ("ni", "你"), ("nihao", "你好"), ("wo", "我"), ("de", "的"), ("shi", "是"),
    ("zhong", "中"), ("wen", "文"), ("zhongwen", "中文"), ("shezhi", "设置"),
    ("she", "设"), ("zhi", "置"), ("anzhuang", "安装"), ("an", "安"), ("zhuang", "装"),
    ("beifen", "备份"), ("bei", "备"), ("fen", "份"), ("huifu", "恢复"), ("hui", "恢"),
    ("fu", "复"), ("guazai", "挂载"), ("gua", "挂"), ("zai", "载"), ("jiemi", "解密"),
    ("jie", "解"), ("mi", "密"), ("qingchu", "清除"), ("qing", "清"), ("chu", "除"),
    ("gaoji", "高级"), ("gao", "高"), ("ji", "级"), ("chongqi", "重启"), ("chong", "重"),
    ("qi", "启"), ("guanyu", "关于"), ("guan", "关"), ("yu", "于"), ("fenqu", "分区"),
    ("qu", "区"), ("guanli", "管理"), ("li", "理"), ("wenjian", "文件"), ("jian", "件"),
    ("zhongduan", "终端"), ("duan", "端"), ("yuyan", "语言"), ("yan", "言"),
    ("shijian", "时间"), ("shi", "时"), ("jian", "间"), ("gengxin", "更新"),
    ("geng", "更"), ("xin", "新"), ("xitong", "系统"), ("xi", "系"), ("tong", "统"),
    ("shuangxitong", "双系统"), ("shuang", "双"), ("rizhi", "日志"), ("ri", "日"),
    ("zhi", "志"), ("daochu", "导出"), ("dao", "导"), ("chu", "出"), ("suoping", "锁屏"),
    ("suo", "锁"), ("ping", "屏"), ("mima", "密码"), ("kongzhizhongxin", "控制中心"),
    ("jietu", "截图"), ("jie", "截"), ("tu", "图"), ("xiping", "熄屏"), ("ping", "屏"),
    ("luping", "录屏"), ("lu", "录"), ("mokuai", "模块"), ("mo", "模"), ("kuai", "块"),
    ("wuxian", "无线"), ("wu", "无"), ("xian", "线"), ("wangluo", "网络"), ("wang", "网"),
    ("luo", "络"), ("lanya", "蓝牙"), ("lan", "蓝"), ("ya", "牙"), ("dianchi", "电池"),
    ("dian", "电"), ("chi", "池"), ("wendu", "温度"), ("wen", "温"), ("du", "度"),
    ("caowei", "槽位"), ("cao", "槽"), ("wei", "位"), ("geshihua", "格式化"),
    ("ge", "格"), ("shi", "式"), ("hua", "化"), ("shuaxin", "刷新"), ("shua", "刷"),
    ("huadong", "滑动"), ("hua", "滑"), ("dong", "动"), ("queren", "确认"),
    ("que", "确"), ("ren", "认"), ("quxiao", "取消"), ("xiao", "消"), ("bangzhu", "帮助"),
    ("ban", "帮"), ("zhu", "助"), ("xiaoyuan", "校园"), ("xiao", "校"), ("yuan", "园"),
    ("ye", "页"), ("mian", "面"), ("kaishi", "开始"), ("kai", "开"), ("shi", "始"),
    ("jieshu", "结束"), ("shu", "束"), ("zan", "暂"), ("bu", "不"), ("jiedong", "解冻"),
    ("dong", "冻"), ("shuju", "数据"), ("ju", "据"), ("neicun", "内存"), ("cun", "存"),
    ("yingpan", "硬盘"), ("pan", "盘"), ("chuliqi", "处理器"), ("li", "理"),
];

const INITIALS: &[&str] = &[
    "n", "nh", "w", "d", "s", "z", "w", "zw", "sz", "s", "z", "az", "a", "z", "bf", "b", "f", "hf", "h", "f",
        "gz", "g", "z", "jm", "j", "m", "qc", "q", "c", "gj", "g", "j", "cq", "c", "q", "gy", "g", "y", "fq",
        "q", "gl", "l", "wj", "j", "zd", "d", "yy", "y", "sj", "s", "j", "gx", "g", "x", "xt", "x", "t", "sxt",
        "s", "rz", "r", "z", "dc", "d", "c", "sp", "s", "p", "mm", "kzzx", "jt", "j", "t", "xp", "p", "lp", "l",
        "mk", "m", "k", "wx", "w", "x", "wl", "w", "l", "ly", "l", "y", "dc", "d", "c", "wd", "w", "d", "cw",
        "c", "w", "gsh", "g", "s", "h", "sx", "s", "hd", "h", "d", "qr", "q", "r", "qx", "x", "bz", "b", "z",
        "xy", "x", "y", "y", "m", "ks", "k", "s", "js", "s", "z", "b", "jd", "d", "sj", "j", "nc", "c", "yp",
        "p", "clq", "l"
];

/// What the pinyin `typed` may become, the exact word first and then those
/// that start with it, each once, at most `most`.
pub fn candidates(typed: &str, most: usize) -> Vec<&'static str> {
    let typed = typed.trim().to_ascii_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<&'static str> = Vec::new();
    for &(pinyin, word) in WORDS {
        if pinyin == typed && !out.contains(&word) {
            out.push(word);
        }
    }
    for &(pinyin, word) in WORDS {
        if pinyin.starts_with(&typed) && !out.contains(&word) {
            out.push(word);
        }
        if out.len() >= most {
            break;
        }
    }
    // The initials of the pinyin, as the recovery's search also knows them.
    for (&(_, word), initials) in WORDS.iter().zip(INITIALS) {
        if *initials == typed && !out.contains(&word) {
            out.push(word);
        }
    }
    for (&(_, word), initials) in WORDS.iter().zip(INITIALS) {
        if initials.starts_with(&typed) && !out.contains(&word) {
            out.push(word);
        }
        if out.len() >= most {
            break;
        }
    }
    out.truncate(most);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_syllable_offers_its_word_first_and_the_ones_that_start_with_it() {
        assert_eq!(candidates("shezhi", 8).first().copied(), Some("设置"));
        assert!(candidates("zhong", 8).contains(&"中文"), "a word that starts with what was typed");
        assert!(candidates("", 8).is_empty());
        assert!(candidates("zzz", 8).is_empty());
        assert!(candidates("shi", 8).len() <= 8);
        assert!(candidates("sz", 8).contains(&"设置"), "initials find 设置");
        assert!(candidates("xt", 8).contains(&"系统"), "initials find 系统");
        assert_eq!(INITIALS.len(), WORDS.len(), "one set of initials for each word");
    }
}
