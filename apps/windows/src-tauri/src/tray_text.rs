pub struct TrayLabels {
    pub connect: &'static str,
    pub open: &'static str,
    pub quit: &'static str,
    pub stopped: &'static str,
    pub starting: &'static str,
    pub running: &'static str,
    pub failed: &'static str,
}

pub fn labels(language: &str) -> TrayLabels {
    match language {
        "zh" => TrayLabels {
            connect: "连接",
            open: "打开 po0-clash",
            quit: "退出",
            stopped: "未连接",
            starting: "正在连接",
            running: "已连接",
            failed: "连接失败",
        },
        "ja" => TrayLabels {
            connect: "接続",
            open: "po0-clashを開く",
            quit: "終了",
            stopped: "未接続",
            starting: "接続中",
            running: "接続済み",
            failed: "接続に失敗しました",
        },
        "ru" => TrayLabels {
            connect: "Подключить",
            open: "Открыть po0-clash",
            quit: "Выйти",
            stopped: "Не подключено",
            starting: "Подключение",
            running: "Подключено",
            failed: "Не удалось подключиться",
        },
        _ => TrayLabels {
            connect: "Connect",
            open: "Open po0-clash",
            quit: "Quit",
            stopped: "Disconnected",
            starting: "Connecting",
            running: "Connected",
            failed: "Connection failed",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_every_interface_language() {
        for language in ["zh", "ja", "ru", "en"] {
            let labels = labels(language);
            assert!(!labels.connect.is_empty());
            assert!(!labels.open.is_empty());
            assert!(!labels.quit.is_empty());
            assert!(!labels.stopped.is_empty());
            assert!(!labels.starting.is_empty());
            assert!(!labels.running.is_empty());
            assert!(!labels.failed.is_empty());
        }
    }

    #[test]
    fn falls_back_to_english_for_an_unknown_language() {
        assert_eq!(labels("de").connect, "Connect");
        assert_eq!(labels("de").failed, "Connection failed");
    }
}
