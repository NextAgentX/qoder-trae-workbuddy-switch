use super::super::alerts::{
    alert_prefix, balance_number, check_checkin_alerts_file, check_quota_alerts_file, due_alerts,
    same_run, told_aside, AlertMark, AlertMarks, AlertWindow, CheckinAlert, CheckinCandidate,
    QuotaAlertAccount, ALERT_KEEP_SECS, ALERT_SAME_RUN_SECS,
};
use super::super::LedgerStore;

fn acct_windows(w: AlertWindow) -> QuotaAlertAccount {
    QuotaAlertAccount {
        provider: "codex".to_string(),
        name: "Codex".to_string(),
        user: "Dee@Example.com".to_string(),
        balance: String::new(),
        error: String::new(),
        as_of: None,
        windows: vec![w],
    }
}

fn win5h(used: f64, resets_at: Option<i64>) -> AlertWindow {
    AlertWindow {
        name: "5h".to_string(),
        model: String::new(),
        used,
        alert_at: 0,
        resets_at,
        reset_secs: 0,
        span_secs: 5 * 3600,
        aside: false,
        pool: String::new(),
        group: false,
    }
}

#[test]
fn alert_prefix_same_run_and_told_aside_exact() {
    assert_eq!(alert_prefix("codex", "Dee@Example.com"), "codex|Dee@Example.com|");
    assert!(same_run(Some(1000), Some(1000 + ALERT_SAME_RUN_SECS - 1), ALERT_SAME_RUN_SECS));
    assert!(!same_run(Some(1000), Some(1000 + ALERT_SAME_RUN_SECS), ALERT_SAME_RUN_SECS));
    assert!(!same_run(None, Some(1000), ALERT_SAME_RUN_SECS));
    assert!(same_run(None, None, ALERT_SAME_RUN_SECS));

    assert!(told_aside(true, "pool-a", 7 * 24 * 3600, false)); // pool weekly
    assert!(!told_aside(true, "pool-a", 5 * 3600, false)); // pool 5h
    assert!(told_aside(true, "", 5 * 3600, true)); // group
    assert!(told_aside(false, "", 5 * 3600, false));
}

#[test]
fn balance_number_upstream_formats_and_rejections() {
    assert_eq!(balance_number("$12.34"), (12.34, true));
    assert_eq!(balance_number("1,234.56 credits"), (1234.56, true));
    assert_eq!(balance_number("$1.5k"), (1500.0, true));
    assert_eq!(balance_number("2K"), (2000.0, true));
    assert_eq!(balance_number("3M"), (3_000_000.0, true));
    assert_eq!(balance_number("3m"), (3.0, true)); // upstream only lowercase k/K and uppercase M
    assert_eq!(balance_number("75% remaining"), (0.0, false));
    assert_eq!(balance_number("-5"), (-5.0, false)); // isAmount rejects negative
    assert_eq!(balance_number("abc"), (0.0, false));
    assert_eq!(balance_number("1.25M"), (1_250_000.0, true));
}

#[test]
fn window_alert_threshold_same_run_and_rearm_below_threshold() {
    let now = 1_767_000_000i64;
    let reset = now + 3600;
    let mut marks = AlertMarks::new();

    // 低于阈值不报
    assert!(due_alerts(&[acct_windows(win5h(85.0, Some(reset)))], &mut marks, 90, 0.0, now).is_empty());
    assert!(marks.is_empty());

    // 达阈值第一次报
    let first = due_alerts(&[acct_windows(win5h(95.0, Some(reset)))], &mut marks, 90, 0.0, now);
    assert_eq!(first.len(), 1);
    assert_eq!(marks.len(), 1);
    assert_eq!(
        marks.keys().next().unwrap(),
        "codex|Dee@Example.com|w|5h|"
    );

    // 同一轮 reset（±10m 内微小抖动）不重报
    let again = due_alerts(
        &[acct_windows(win5h(96.0, Some(reset + 300)))],
        &mut marks,
        90,
        0.0,
        now + 120,
    );
    assert!(again.is_empty());

    // 跌到阈值以下：标记被清除（重臂）
    assert!(due_alerts(&[acct_windows(win5h(20.0, Some(reset)))], &mut marks, 90, 0.0, now + 200).is_empty());
    assert!(marks.is_empty());

    // 再次越阈值 → 再次提醒（上游行为：允许用户在恢复后又超阈值时再收到通知）
    assert_eq!(
        due_alerts(&[acct_windows(win5h(93.0, Some(reset)))], &mut marks, 90, 0.0, now + 300).len(),
        1
    );

    // reset 变化超过 10m → 新一轮窗口 → 再报一次
    assert_eq!(
        due_alerts(&[acct_windows(win5h(95.0, Some(reset + 3600)))], &mut marks, 90, 0.0, now + 400).len(),
        1
    );
}

#[test]
fn alert_error_or_asof_neither_alerts_nor_clears_marks_and_stale_prune() {
    let now = 1_767_000_000i64;
    let mut marks = AlertMarks::new();
    due_alerts(&[acct_windows(win5h(95.0, Some(now + 3600)))], &mut marks, 90, 0.0, now);
    assert_eq!(marks.len(), 1);

    // 读取失败：即便 used 低也不清除标记、也不弹窗
    let mut err_q = acct_windows(win5h(10.0, Some(now + 3600)));
    err_q.error = "network down".to_string();
    assert!(due_alerts(&[err_q], &mut marks, 90, 0.0, now + 60).is_empty());
    assert_eq!(marks.len(), 1, "failed read must not clear alert mark");

    // AsOf 旧读数同样不清标记
    let mut asof_q = acct_windows(win5h(10.0, Some(now + 3600)));
    asof_q.as_of = Some(now - 3600);
    assert!(due_alerts(&[asof_q], &mut marks, 90, 0.0, now + 120).is_empty());
    assert_eq!(marks.len(), 1);

    // 完全未读到的账户标记：40 天内保留，超过 40 天清理
    let other_key = "removed|x|b".to_string();
    marks.insert(
        other_key.clone(),
        AlertMark {
            at_unix: now - ALERT_KEEP_SECS + 100,
            until_unix: None,
            usable_unix: None,
        },
    );
    let _ = due_alerts(&[], &mut marks, 90, 0.0, now);
    assert!(marks.contains_key(&other_key), "unseen mark younger than 40d kept");
    let _ = due_alerts(&[], &mut marks, 90, 0.0, now + 200);
    assert!(!marks.contains_key(&other_key), "unseen mark older than 40d pruned");
}

#[test]
fn balance_alert_low_balance_persists_until_topup_then_rearms() {
    let now = 1_767_000_000i64;
    let mut marks = AlertMarks::new();
    let mk_acct = |bal: &str| QuotaAlertAccount {
        provider: "deepseek".to_string(),
        user: "u".to_string(),
        balance: bal.to_string(),
        ..QuotaAlertAccount::default()
    };

    assert_eq!(due_alerts(&[mk_acct("$3.00")], &mut marks, 0, 5.0, now).len(), 1);
    // 余额仍低（甚至更低）：余额告警已存在则不重发（上游 line 140）
    assert_eq!(due_alerts(&[mk_acct("$2.00")], &mut marks, 0, 5.0, now + 60).len(), 0);
    // 充值高于阈值：清除标记
    assert_eq!(due_alerts(&[mk_acct("$6.50")], &mut marks, 0, 5.0, now + 120).len(), 0);
    assert!(marks.is_empty());
    // 再次降到阈值下：重新提醒
    assert_eq!(due_alerts(&[mk_acct("$4.00")], &mut marks, 0, 5.0, now + 180).len(), 1);
}

#[test]
fn per_window_alert_at_overrides_global_threshold() {
    let now = 1_767_000_000i64;
    let mut marks = AlertMarks::new();
    let mut w = win5h(60.0, Some(now + 3600));
    w.alert_at = 50; // 配额组自定义阈值
    assert_eq!(due_alerts(&[acct_windows(w)], &mut marks, 90, 0.0, now).len(), 1);
}

#[test]
fn usage_alert_file_persists_across_restart_and_writes_rfc3339_json() {
    let dir = tempfile::tempdir().unwrap();
    let now = 1_767_000_000i64;
    let mut q = acct_windows(win5h(95.0, Some(now + 3600)));
    q.balance = "$1.50".to_string();

    let first = check_quota_alerts_file(dir.path(), &[q.clone()], 90, 5.0, now).unwrap();
    assert_eq!(first.len(), 2, "1 window alert + 1 balance alert");
    assert!(!dir.path().join("usage-alerts.json.lock").exists(), "lock file cleaned up on drop");

    // 检查文件 JSON 中 at/until 是 RFC3339 字符串而非 unix 数字
    let raw: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("usage-alerts.json")).unwrap(),
    )
    .unwrap();
    let first_mark = raw.as_object().unwrap().values().next().unwrap();
    assert!(first_mark["at"].is_string());

    // 模拟进程重启：全新的调用（无任何内存状态）重读同一文件 → 0 重复通知
    let after_restart = check_quota_alerts_file(dir.path(), &[q], 90, 5.0, now + 30).unwrap();
    assert!(after_restart.is_empty(), "restart must not re-notify already shown alerts");
}

fn candidate(key: &str, outcome: &str) -> CheckinCandidate {
    CheckinCandidate {
        mark_key: key.to_string(),
        alert: CheckinAlert {
            provider: "workbuddy".to_string(),
            name: "WorkBuddy".to_string(),
            user: "u@example.com".to_string(),
            outcome: outcome.to_string(),
            reason: "daily check-in failed".to_string(),
            account: String::new(),
        },
        record_present: true,
        due_to_tell: true,
        worked_since_mark: false,
        file_unread: false,
    }
}

#[test]
fn checkin_alert_dedup_across_restart_and_worked_since_settle() {
    let dir = tempfile::tempdir().unwrap();
    let now = 1_767_000_000i64;
    let c1 = candidate("wb|acct1", "failed");
    let c2 = candidate("wb|acct2", "failed");

    let r1 = check_checkin_alerts_file(dir.path(), &[c1.clone(), c2.clone()], now).unwrap();
    assert_eq!(r1.len(), 2);
    let path = dir.path().join("checkin-alerts.json");
    assert!(path.is_file());

    // 重启 → 0 重复通知
    let r2 = check_checkin_alerts_file(dir.path(), &[c1.clone(), c2.clone()], now + 120).unwrap();
    assert_eq!(r2.len(), 0);

    // acct1 之后手动签到成功（在 recs 中，但不再属于 due）→ settle 清除其标记且本轮不弹窗
    let mut worked = candidate("wb|acct1", "success");
    worked.due_to_tell = false;
    worked.worked_since_mark = true;
    let r3 = check_checkin_alerts_file(dir.path(), &[worked, c2.clone()], now + 3600).unwrap();
    assert_eq!(r3.len(), 0, "successful checkin settles mark without alerting");

    // acct1 次日再次失败 → 因标记已 settle 清除，允许重新提醒一次
    let mut again_fail = candidate("wb|acct1", "failed");
    again_fail.alert.outcome = "failed-next-day".to_string();
    let r4 = check_checkin_alerts_file(dir.path(), &[again_fail, c2], now + 86_400).unwrap();
    assert_eq!(r4.len(), 1);
    assert_eq!(r4[0].outcome, "failed-next-day");
}

#[test]
fn checkin_corrupt_marks_file_is_fail_closed_unknown_not_untold() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checkin-alerts.json");
    // 无文件时正常提醒并建立标记
    let r1 = check_checkin_alerts_file(dir.path(), &[candidate("wb|a", "failed")], 1000).unwrap();
    assert_eq!(r1.len(), 1);

    // 文件损坏 → known=false：绝不当作“未提醒过”重发，也绝不覆盖损坏文件
    std::fs::write(&path, b"{corrupted-by-crash").unwrap();
    let r2 = check_checkin_alerts_file(dir.path(), &[candidate("wb|new-account", "failed")], 2000).unwrap();
    assert_eq!(r2.len(), 0, "corrupt marks file means unknown, never re-blast all alerts");
    assert_eq!(std::fs::read(&path).unwrap(), b"{corrupted-by-crash", "corrupt file must not be overwritten");

    // JSON null / 非对象也视为损坏（known=false）
    std::fs::write(&path, b"null").unwrap();
    assert_eq!(
        check_checkin_alerts_file(dir.path(), &[candidate("wb|new", "failed")], 3000).unwrap().len(),
        0
    );
    std::fs::write(&path, b"[]").unwrap();
    assert_eq!(
        check_checkin_alerts_file(dir.path(), &[candidate("wb|new", "failed")], 3000).unwrap().len(),
        0
    );
}

#[test]
fn two_concurrent_magpie_instances_on_same_dir_never_double_tell() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let p = path.clone();
            std::thread::spawn(move || {
                check_checkin_alerts_file(&p, &[candidate("wb|shared", "failed")], 5000).unwrap()
            })
        })
        .collect();
    let total: usize = handles.into_iter().map(|h| h.join().unwrap().len()).sum();
    assert_eq!(total, 1, "two concurrent magpies must tell a checkin failure only once");
}

#[test]
fn sqlite_alert_marks_persist_across_store_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ledger.sqlite");
    let now = 1_767_000_000i64;
    {
        let store = LedgerStore::open(&db).unwrap();
        let mut q = acct_windows(win5h(95.0, Some(now + 3600)));
        q.user = "u".to_string();
        assert_eq!(store.check_quota_alerts(&[q], 90, 0.0, now).unwrap().len(), 1);
        assert_eq!(store.check_checkin_alerts(&[candidate("wb|db", "failed")], now).unwrap().len(), 1);
    }
    // 关闭后重新打开磁盘文件（模拟完整进程重启）
    let store2 = LedgerStore::open(&db).unwrap();
    let mut q2 = acct_windows(win5h(95.0, Some(now + 3600)));
    q2.user = "u".to_string();
    assert_eq!(store2.check_quota_alerts(&[q2], 90, 0.0, now + 60).unwrap().len(), 0);
    assert_eq!(store2.check_checkin_alerts(&[candidate("wb|db", "failed")], now + 60).unwrap().len(), 0);
    let rows: i64 = store2
        .with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM alert_marks", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(rows, 2, "both usage and checkin marks persisted in alert_marks table");
}
