//! 本机的防窥策略、本机输入偏好和 Windows 防窥方式。写入配置成功后才更新运行状态。

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::{HUB, publish};
use crate::config::{self, PrivacyPolicy};
use crate::status::{PrivacySettings, StatusHub};

pub(crate) fn current() -> PrivacySettings {
    #[cfg(windows)]
    let image = super::saver::has_image();
    let w = HUB.wants.lock().unwrap();
    PrivacySettings {
        policy: Some(w.policy),
        #[cfg(target_os = "macos")]
        local_input: Some(w.allow_local_input),
        #[cfg(windows)]
        saver: super::saver::supported().then_some(w.saver),
        #[cfg(windows)]
        saver_usb: super::saver::supported().then_some(w.saver_usb),
        #[cfg(windows)]
        image,
        ..Default::default()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Change {
    Policy(PrivacyPolicy),
    #[cfg(target_os = "macos")]
    LocalInput(bool),
    #[cfg(windows)]
    Saver(bool),
    #[cfg(windows)]
    SaverUsb(bool),
    #[cfg(windows)]
    Image(Option<String>),
}

// app_action 会写日志，不能把用户的图片也写进去。
impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Policy(policy) => write!(f, "Policy({policy:?})"),
            #[cfg(target_os = "macos")]
            Self::LocalInput(on) => write!(f, "LocalInput({on})"),
            #[cfg(windows)]
            Self::Saver(on) => write!(f, "Saver({on})"),
            #[cfg(windows)]
            Self::SaverUsb(on) => write!(f, "SaverUsb({on})"),
            #[cfg(windows)]
            Self::Image(data) => write!(f, "Image({})", data.is_some()),
        }
    }
}

pub(crate) fn set(hub: &StatusHub, change: Change) {
    // 多个托盘可能同时修改，保存和通知按同一顺序进行。不要拿着管理线程的锁解码或写文件。
    static SAVE: Mutex<()> = Mutex::new(());
    let _guard = SAVE.lock().unwrap();
    let Some(mut settings) = hub.borrow().host.privacy_settings else {
        return;
    };
    let result = match change {
        Change::Policy(policy) => config::save_privacy_policy(policy).map(|()| {
            settings.policy = Some(policy);
            let mut w = HUB.wants.lock().unwrap();
            w.set_policy(policy);
            publish(&w);
            w.poke();
        }),
        #[cfg(target_os = "macos")]
        Change::LocalInput(_)
            if settings.local_input.is_none()
                || settings.policy == Some(PrivacyPolicy::Disabled) =>
        {
            Err(anyhow::anyhow!("local input settings are not available"))
        }
        #[cfg(target_os = "macos")]
        Change::LocalInput(on) => config::save_privacy_allow_local_input(on).map(|()| {
            settings.local_input = Some(on);
            HUB.wants.lock().unwrap().allow_local_input = on;
        }),
        #[cfg(windows)]
        _ if settings.saver.is_none() || settings.policy == Some(PrivacyPolicy::Disabled) => {
            Err(anyhow::anyhow!("the privacy screen is not available"))
        }
        #[cfg(windows)]
        Change::Saver(on) => config::save_privacy_saver(on).map(|()| {
            settings.saver = Some(on);
            let mut w = HUB.wants.lock().unwrap();
            w.saver = on;
            if !w.privacy(std::time::Instant::now()) {
                w.failed = None;
            }
            publish(&w);
        }),
        #[cfg(windows)]
        Change::SaverUsb(_) if settings.saver != Some(true) || settings.saver_usb.is_none() => {
            Err(anyhow::anyhow!("select the privacy screen first"))
        }
        #[cfg(windows)]
        Change::SaverUsb(on) => config::save_privacy_saver_usb(on).map(|()| {
            settings.saver_usb = Some(on);
            HUB.wants.lock().unwrap().saver_usb = on;
        }),
        #[cfg(windows)]
        Change::Image(data) => {
            super::saver::set_image(data.as_deref()).map(|()| settings.image = data.is_some())
        }
    };
    settings.revision = settings.revision.wrapping_add(1);
    settings.failed = result.is_err();
    if let Err(e) = result {
        tracing::warn!("can't save the privacy settings: {e:#}");
    }
    hub.send_modify(|s| s.host.privacy_settings = Some(settings));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_and_legacy_method_settings_use_the_console_format() {
        use serde_json::{from_value, json, to_value};
        let legacy: PrivacySettings = from_value(json!({
            "saver": true, "image": false, "revision": 1, "failed": false
        }))
        .unwrap();
        assert_eq!(legacy.policy, None);
        assert_eq!(legacy.saver, Some(true));
        assert_eq!(legacy.saver_usb, None);
        assert_eq!(legacy.local_input, None);
        #[cfg(target_os = "macos")]
        assert_eq!(
            to_value(Change::LocalInput(true)).unwrap(),
            json!({"localInput": true})
        );
        #[cfg(windows)]
        assert_eq!(
            to_value(Change::SaverUsb(true)).unwrap(),
            json!({"saverUsb": true})
        );
        for (policy, name) in [
            (PrivacyPolicy::Disabled, "disabled"),
            (PrivacyPolicy::Manual, "manual"),
            (PrivacyPolicy::Automatic, "automatic"),
        ] {
            let change = to_value(Change::Policy(policy)).unwrap();
            assert_eq!(change, json!({"policy": name}));
            let action: crate::Action =
                from_value(json!({"cmd": "setPrivacySettings", "change": change})).unwrap();
            assert!(
                matches!(action, crate::Action::SetPrivacySettings { change: Change::Policy(p) } if p == policy)
            );
        }
    }
}
