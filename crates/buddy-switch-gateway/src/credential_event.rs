//! B1 凭据失效事件：网关侧落台账的可测接缝（R3-2）。
//!
//! 中继在看到 401/403/12153（`AuthRejected` / `SessionDead` / `AuthDead`）时，
//! 调 [`buddy_switch_core::modules::credential_health::record_revocation`] 落一条吊销事件。
//! 本模块只提供隔离 home 下的写读往返测试；真正的分类与调用点在
//! `trae/routes.rs`、`qoder/routes.rs`、`routes/relay.rs`。

#[cfg(test)]
mod tests {
    use buddy_switch_core::modules::credential_health;
    use std::sync::{Mutex, MutexGuard};

    /// 串行化所有改 `BUDDY_SWITCH_HOME` 的用例（env 是进程级全局状态）。
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// 把 home 指向隔离目录，并在 drop 时恢复 env 与清理目录。
    struct EnvGuard {
        _lock: MutexGuard<'static, ()>,
        previous_new: Option<std::ffi::OsString>,
        home: std::path::PathBuf,
    }

    impl EnvGuard {
        fn set(home: std::path::PathBuf) -> Self {
            let lock = ENV_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let previous_new = std::env::var_os("BUDDY_SWITCH_HOME");
            std::env::set_var("BUDDY_SWITCH_HOME", &home);
            Self {
                _lock: lock,
                previous_new,
                home,
            }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.previous_new.take() {
                Some(value) => std::env::set_var("BUDDY_SWITCH_HOME", value),
                None => std::env::remove_var("BUDDY_SWITCH_HOME"),
            }
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    /// B1：网关记一次 401 吊销后，台账能按产品 + 区域 + 账号读回该事件。
    ///
    /// 正例：记录成功、时间线含 `source=gateway`、业务码 401；负例：换账号/产品读不到。
    #[test]
    fn gateway_revocation_is_written_and_read_back() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-cred-event-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = EnvGuard::set(dir);

        let insight = credential_health::record_revocation(
            "trae",
            "cn",
            "uid-a",
            Some(401),
            None,
            "gateway",
            "invalid token",
        );
        assert!(insight.is_some(), "台账写入应返回 insight");

        let timeline = credential_health::timeline("trae", Some("cn"), "uid-a");
        assert_eq!(timeline["ok"], serde_json::json!(true));
        let events = timeline["events"].as_array().expect("events 数组");
        assert_eq!(events.len(), 1, "应恰好一条吊销事件");
        let event = &events[0];
        assert_eq!(event["source"], serde_json::json!("gateway"));
        assert_eq!(event["code"], serde_json::json!(401));
        assert_eq!(event["detail"], serde_json::json!("invalid token"));

        // 负例：别的账号 / 产品读不到这条事件。
        let other = credential_health::timeline("trae", Some("cn"), "uid-b");
        assert_eq!(other["events"].as_array().unwrap().len(), 0);
        let other_product = credential_health::timeline("qoder", Some("cn"), "uid-a");
        assert_eq!(other_product["events"].as_array().unwrap().len(), 0);
    }
}
