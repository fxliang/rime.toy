use crate::protocol::model::{AuxiliaryKind, InputContext, Text};
use crate::protocol::rime::RimeNotification;
use std::time::{Duration, Instant};
use windows::Win32::Globalization::{GetSystemDefaultUILanguage, GetUserDefaultUILanguage};

#[derive(Clone, Copy)]
pub(super) enum Language {
    English,
    Simplified,
    Traditional,
}

impl Language {
    pub(super) fn resolve(language: &str) -> Self {
        match language {
            "en" | "en_US" | "en-US" => Self::English,
            "zh-Hant" | "zh-TW" | "zh_TW" | "zh-HK" | "zh-MO" => Self::Traditional,
            "zh-Hans" | "zh-CN" | "zh_CN" | "zh" => Self::Simplified,
            _ => {
                let mut id = unsafe { GetUserDefaultUILanguage() };
                if id == 0 {
                    id = unsafe { GetSystemDefaultUILanguage() };
                }
                match (id & 0x3ff, id >> 10) {
                    (4, 1 | 3 | 5) => Self::Traditional,
                    (4, _) => Self::Simplified,
                    _ => Self::English,
                }
            }
        }
    }

    fn message<'a>(&self, notification: &'a RimeNotification) -> &'a str {
        use RimeNotification::*;
        let english = matches!(self, Self::English);
        match notification {
            OptionLabel(_, label) => label,
            AsciiMode(true) if english => "English",
            AsciiMode(false) if english => "Chinese",
            AsciiMode(true) => "英文",
            AsciiMode(false) => "中文",
            DeployStart if english => "Deploying",
            DeployStart => "正在部署",
            DeploySuccess if english => "Deployment completed",
            DeploySuccess => "部署完成",
            SyncStart if english => "Synchronizing user data",
            SyncStart if matches!(self, Self::Traditional) => "正在同步使用者資料",
            SyncStart => "正在同步用户数据",
            SyncSuccess if english => "User data synchronized",
            SyncSuccess if matches!(self, Self::Traditional) => "使用者資料同步完成",
            SyncSuccess => "用户数据同步完成",
            SyncFailure if english => "User data synchronization failed. Check the log.",
            SyncFailure if matches!(self, Self::Traditional) => "使用者資料同步失敗，請查看日誌",
            SyncFailure => "用户数据同步失败，请查看日志",
            DeployFailure => match self {
                Self::English => "Deployment failed. Check the log.",
                Self::Simplified => "部署失败，请查看日志",
                Self::Traditional => "部署失敗，請查看日誌",
            },
        }
    }
}

#[cfg(feature = "librime")]
pub(super) fn deployment_text(language: &str, notification: &RimeNotification) -> String {
    Language::resolve(language).message(notification).to_owned()
}

pub(super) struct Notifications {
    language: Language,
    duration: Duration,
    pub deadline: Option<Instant>,
}

impl Notifications {
    pub fn new(language: &str, millis: u32) -> Self {
        Self {
            language: Language::resolve(language),
            duration: Duration::from_millis(millis.into()),
            deadline: None,
        }
    }

    /// A key release often follows the switch immediately. Preserve the active
    /// tip across empty updates without extending its lifetime.
    pub fn merge(
        &mut self,
        previous: &InputContext,
        next: &mut InputContext,
        composing: bool,
        notification: Option<&RimeNotification>,
        now: Instant,
    ) {
        if composing || !next.is_empty() || self.duration.is_zero() {
            self.deadline = None;
        } else if let Some(event) = notification {
            next.auxiliary = Text::new(self.language.message(event));
            next.auxiliary_kind = match event {
                RimeNotification::AsciiMode(_) => Some(AuxiliaryKind::AsciiMode),
                RimeNotification::OptionLabel(kind, _) => Some(*kind),
                RimeNotification::DeployStart | RimeNotification::SyncStart => {
                    Some(AuxiliaryKind::Deploying)
                }
                _ => None,
            };
            self.deadline = Some(now + self.duration);
        } else if self.deadline.is_some_and(|end| end > now) {
            next.auxiliary.clone_from(&previous.auxiliary);
            next.auxiliary_kind = previous.auxiliary_kind;
        } else {
            self.deadline = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_resets_timeout_and_zero_disables_tips() {
        let mut tips = Notifications::new("en", 800);
        let now = Instant::now();
        let mut first = InputContext::default();
        tips.merge(
            &InputContext::default(),
            &mut first,
            false,
            Some(&RimeNotification::AsciiMode(false)),
            now,
        );
        assert_eq!(first.auxiliary.value, "Chinese");
        let mut next = InputContext::default();
        tips.merge(
            &first,
            &mut next,
            false,
            Some(&RimeNotification::OptionLabel(
                AuxiliaryKind::FullShape,
                "全寬".into(),
            )),
            now + Duration::from_millis(500),
        );
        assert_eq!(next.auxiliary.value, "全寬");
        assert_eq!(next.auxiliary_kind, Some(AuxiliaryKind::FullShape));
        assert_eq!(tips.deadline, Some(now + Duration::from_millis(1300)));
        let mut off = Notifications::new("zh-TW", 0);
        let mut empty = InputContext::default();
        off.merge(
            &next,
            &mut empty,
            false,
            Some(&RimeNotification::AsciiMode(false)),
            now,
        );
        assert!(empty.is_empty());
        assert!(off.deadline.is_none());
    }

    #[test]
    fn engine_auxiliary_takes_priority_and_is_never_timed_out() {
        let mut tips = Notifications::new("zh-Hant", 500);
        let mut context = InputContext {
            auxiliary: Text::new("自訂"),
            ..Default::default()
        };
        tips.merge(
            &InputContext::default(),
            &mut context,
            false,
            Some(&RimeNotification::DeployFailure),
            Instant::now(),
        );
        assert_eq!(context.auxiliary.value, "自訂");
        assert!(tips.deadline.is_none());
        assert_eq!(
            tips.language.message(&RimeNotification::DeployFailure),
            "部署失敗，請查看日誌"
        );
    }
}
