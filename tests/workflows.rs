use bg_pr3a::{
    Result,
    core::{self, Config, PostData, Variable, report, scheduler},
    database as db,
    ipc::{Rejection, Telegram},
};
use chrono::{TimeZone, Utc};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[derive(Default)]
struct Mock {
    calls: Vec<Value>,
    replies: std::collections::VecDeque<Result<Value>>,
}
impl Telegram for Mock {
    fn call(&mut self, req: Value) -> Result<Value> {
        self.calls.push(req);
        self.replies.pop_front().expect("mock expectation")
    }
}
fn fixture(root: &Path) -> Result<rusqlite::Connection> {
    let mut db = db::connect(root)?;
    db.execute(
        "INSERT INTO accounts(id,source,title,username) VALUES (31,'demo.session','Publisher','')",
        [],
    )?;
    db.execute("INSERT INTO groups(id,input,peer,title,membership) VALUES (1,'https://t.me/teamone',-21,'Nhóm thử','member')",[])?;
    db::authorize(&mut db, 1, 31, "Thông báo nội bộ đã duyệt")?;
    db::save_post(
        &mut db,
        None,
        &PostData {
            title: "Tiêu đề".into(),
            content: "Nội dung".into(),
            preset: "plain".into(),
            ..Default::default()
        },
    )?;
    Ok(db)
}

#[test]
fn config_validation_atomic_and_local_rotation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut c = Config::load(root.path())?;
    assert_eq!(c.schedule.times[0].to_string(), "09:00:00");
    assert!(!c.report.enabled);
    let backup = fs::read(Config::path(root.path()))?;
    c.campaign.groups_per_run = 0;
    assert!(c.save(root.path()).is_err());
    assert_eq!(backup, fs::read(Config::path(root.path()))?);
    let c = Config::load(root.path())?;
    let before = Utc.with_ymd_and_hms(2026, 12, 9, 16, 59, 59).unwrap();
    let after = before + chrono::Duration::seconds(2);
    core::log(root.path(), &c, before, "info", "worker", None, "start")?;
    core::log(
        root.path(),
        &c,
        after,
        "warn",
        "report",
        Some(1),
        "uncertain",
    )?;
    assert!(root.path().join("logs/2026-12-09.log.gz").is_file());
    assert!(root.path().join("logs/2026-12-10.log").is_file());
    assert_eq!(
        core::read_logs(root.path(), c.local(before).date_naive(), "start", 10)?.len(),
        1
    );
    Ok(())
}

#[test]
fn profile_scanning_and_links() -> Result<()> {
    let root = tempfile::tempdir()?;
    assert!(core::scan(root.path())?.is_empty());
    for n in 0..7 {
        let folder = root.path().join(n.to_string());
        fs::create_dir(&folder)?;
        fs::write(folder.join("2FA.txt"), "secret fixture")?;
        if n == 0 {
            fs::create_dir(folder.join("tdata"))?;
        }
        if n == 1 {
            fs::write(folder.join("invalid.session"), "invalid")?;
        }
    }
    let profiles = core::scan(root.path())?;
    assert_eq!(profiles.len(), 7);
    assert!(profiles[0].tdata);
    assert_eq!(profiles[0].status, "missing");
    assert_eq!(profiles[1].status, "invalid");
    let links = core::links(
        "t.me/TeamOne, https://telegram.me/teamone\nhttps://t.me/joinchat/abcD-E; https://example.com/a",
    );
    assert_eq!(links.len(), 3);
    assert_eq!(links[0].as_ref().unwrap(), "https://t.me/teamone");
    assert_eq!(links[1].as_ref().unwrap(), "https://t.me/+abcD-E");
    assert!(links[2].is_err());
    Ok(())
}

#[test]
fn html_safe_for_links_and_unicode() -> Result<()> {
    let mut post = PostData {
        title: "🐱 <b>".into(),
        content: "A & B".into(),
        ..Default::default()
    };
    post.variables.insert(
        "home".into(),
        Variable::Link {
            label: "Xem 😀".into(),
            url: "https://example.org/?x=1&y=2".into(),
        },
    );
    let rendered = core::render("{{title}} {{content}} {{home}}", &post)?;
    assert_eq!(rendered.text, "🐱 <b> A & B Xem 😀");
    assert!(rendered.html.contains("🐱 &lt;b&gt; A &amp; B <a"));
    assert!(rendered.html.contains("x=1&amp;y=2"));
    assert!(core::render("{{unknown}}", &post).is_err());
    Ok(())
}

#[test]
fn preview_revocation_dedup_and_no_retry() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cfg = Config::load(root.path())?;
    let mut db = fixture(root.path())?;
    let plan = core::preview(&db, &cfg, Utc::now())?;
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(
        db.query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))?,
        0
    );
    let revoked = db::save_plan(&db, &plan)?;
    db::revoke(&db, 1)?;
    let mut worker = Mock::default();
    core::run(root.path(), &mut db, &cfg, &mut worker, revoked)?;
    assert!(worker.calls.is_empty());
    db::authorize(&mut db, 1, 31, "Phạm vi mới")?;
    let changed = core::preview(&db, &cfg, Utc::now())?;
    let run = db::save_plan(&db, &changed)?;
    worker
        .replies
        .push_back(Err("dropped after request".into()));
    core::run(root.path(), &mut db, &cfg, &mut worker, run)?;
    assert_eq!(worker.calls.len(), 1);
    assert_eq!(
        db.query_row("SELECT state FROM publish_intents", [], |r| r
            .get::<_, String>(0))?,
        "uncertain"
    );
    assert!(core::preview(&db, &cfg, Utc::now())?.entries.is_empty());
    assert!(core::run(root.path(), &mut db, &cfg, &mut worker, run).is_err());
    assert!(core::preview(&db, &cfg, Utc::now())?.entries.is_empty());
    Ok(())
}

#[test]
fn floodwait_is_stored_and_lock_is_exclusive() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cfg = Config::load(root.path())?;
    let mut db = fixture(root.path())?;
    let guard = core::lock(root.path())?;
    assert!(core::lock(root.path()).is_err());
    let run = db::save_plan(&db, &core::preview(&db, &cfg, Utc::now())?)?;
    let mut worker = Mock::default();
    worker.replies.push_back(Err(Box::new(Rejection {
        code: "flood_wait".into(),
        seconds: Some(30),
    })));
    core::run(root.path(), &mut db, &cfg, &mut worker, run)?;
    assert!(core::blocked(&db)?);
    assert_eq!(worker.calls.len(), 1);
    assert_eq!(worker.calls[0]["account"], 31);
    drop(guard);
    assert!(core::lock(root.path()).is_ok());
    Ok(())
}

#[test]
fn schedule_slots_are_local_and_skip_missed() -> Result<()> {
    let cfg = Config::default();
    let now = Utc.with_ymd_and_hms(2026, 12, 9, 2, 0, 40).unwrap();
    let mut approved = scheduler::Approved {
        kind: scheduler::ScheduleKind::DaysOfWeek { days: vec![3] },
        timezone: cfg.general.timezone,
        times: vec!["09:00:00".parse()?, "10:30:00".parse()?],
        missed: core::Missed::Skip,
        limit: 5,
        mode: core::Mode::SamePost,
        approved: now - chrono::Duration::days(1),
        new_cycle: false,
        preset: None,
    };
    assert_eq!(
        approved.due(now).unwrap(),
        Utc.with_ymd_and_hms(2026, 12, 9, 2, 0, 0).unwrap()
    );
    assert!(approved.due(now + chrono::Duration::minutes(5)).is_none());
    approved.missed = core::Missed::CatchUp;
    assert!(approved.due(now + chrono::Duration::minutes(5)).is_some());
    Ok(())
}

#[test]
fn report_is_separate_and_reconciles_before_retry() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut cfg = Config::load(root.path())?;
    cfg.report.enabled = true;
    cfg.capture.mode = core::CaptureMode::Receipt;
    let mut db = fixture(root.path())?;
    assert!(report::remember_identity(&db, &json!({"state":"ready","id":31})).is_err());
    report::remember_identity(&db, &json!({"state":"ready","id":88}))?;
    let mut worker = Mock::default();
    worker.replies.push_back(Ok(
        json!({"peer":-75,"title":"Nhận báo cáo","membership":"member"}),
    ));
    report::set_target(&db, &mut worker, "https://t.me/reporting", false)?;
    let run = db::save_plan(&db, &core::preview(&db, &cfg, Utc::now())?)?;
    worker
        .replies
        .push_back(Ok(json!({"message":905,"link":"https://t.me/teamone/905"})));
    worker
        .replies
        .push_back(Err("worker pipe interrupted".into()));
    core::run(root.path(), &mut db, &cfg, &mut worker, run)?;
    let evidence = db.query_row("SELECT intent,path FROM captures", [], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })?;
    assert_eq!(&fs::read(&evidence.1)?[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        worker
            .calls
            .iter()
            .map(|r| r["op"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["report_group", "publish", "report_send"]
    );
    assert_eq!(worker.calls[2]["account"], 88);
    assert_eq!(worker.calls[2]["peer"], -75);
    let id = db.query_row("SELECT id FROM reports WHERE status='uncertain'", [], |r| {
        r.get(0)
    })?;
    worker.replies.push_back(Ok(json!({"messages":[]})));
    assert!(report::retry(root.path(), &db, &cfg, &mut worker, id).is_err());
    worker.replies.push_back(Ok(json!({"messages":[852]})));
    report::retry(root.path(), &db, &cfg, &mut worker, id)?;
    assert_eq!(worker.calls.last().unwrap()["op"], "report_check");
    worker.replies.push_back(Ok(json!({"messages":[853]})));
    report::after_run(root.path(), &mut db, &cfg, &mut worker, run)?;
    report::after_run(root.path(), &mut db, &cfg, &mut worker, run)?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM reports", [], |r| r.get::<_, i64>(0))?,
        2
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM reports WHERE status='sent'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        2
    );
    let _ = core::capture(root.path(), &db, &cfg, evidence.0)?;
    assert_eq!(
        worker.calls.iter().filter(|r| r["op"] == "publish").count(),
        1
    );
    assert!(core::read_logs(root.path(), cfg.local(Utc::now()).date_naive(), "", 20)?.len() > 3);
    Ok(())
}

#[test]
fn crash_recovery_retains_uncertain_delivery() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cfg = Config::load(root.path())?;
    let mut db = fixture(root.path())?;
    let plan = core::preview(&db, &cfg, Utc::now())?;
    let run = db::save_plan(&db, &plan)?;
    db.execute("UPDATE runs SET state='running' WHERE id=?", [run])?;
    db.execute(
        "INSERT INTO publish_intents(run,cycle,peer,version,state) VALUES (?,?,?,?,'sending')",
        params![
            run,
            plan.cycle,
            plan.entries[0].peer,
            plan.entries[0].version
        ],
    )?;
    db::recover(&mut db)?;
    assert_eq!(db::plan(&db, run)?.1, "interrupted");
    assert!(core::preview(&db, &cfg, Utc::now())?.entries.is_empty());
    Ok(())
}

#[test]
fn publication_log_reports_only_confirmed_selected_posts_to_the_previewed_group() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cfg = Config::load(root.path())?;
    let mut db = fixture(root.path())?;
    let plan = core::preview(&db, &cfg, Utc::now())?;
    let run = db::save_plan(&db, &plan)?;
    assert!(report::recent_publications(&db)?.is_empty());

    let mut worker = Mock::default();
    worker
        .replies
        .push_back(Ok(json!({"message":905,"link":"https://t.me/teamone/905"})));
    core::run(root.path(), &mut db, &cfg, &mut worker, run)?;
    let records = report::recent_publications(&db)?;
    assert_eq!(records.len(), 1);
    let id = records[0].id;
    assert!(report::prepare_selected(&db, &cfg, &[id]).is_err());

    report::remember_identity(&db, &json!({"state":"ready","id":88}))?;
    worker.replies.push_back(Ok(
        json!({"peer":-75,"title":"Nhận báo cáo","membership":"member"}),
    ));
    report::set_target(&db, &mut worker, "https://t.me/reporting", false)?;
    assert!(report::prepare_selected(&db, &cfg, &[id, i64::MAX]).is_err());
    let preview = report::prepare_selected(&db, &cfg, &[id, id])?;
    assert_eq!(preview.post_count, 1);
    assert!(preview.messages[0].contains("Tiêu đề"));
    assert!(preview.messages[0].contains("https://t.me/teamone/905"));

    db.execute("UPDATE report_target SET peer=-76", [])?;
    assert!(
        report::send_selected(root.path(), &mut db, &cfg, &mut worker, preview.clone()).is_err()
    );
    assert_eq!(worker.calls.len(), 2);
    db.execute("UPDATE report_target SET peer=-75", [])?;

    worker.replies.push_back(Ok(json!({"messages":[149]})));
    assert_eq!(
        report::send_selected(root.path(), &mut db, &cfg, &mut worker, preview.clone())?,
        1
    );
    report::send_selected(root.path(), &mut db, &cfg, &mut worker, preview)?;
    assert_eq!(worker.calls.len(), 3);
    assert_eq!(worker.calls[2]["op"], "report_send");
    assert_eq!(worker.calls[2]["peer"], -75);
    assert_eq!(worker.calls[2]["account"], 88);
    assert!(
        worker.calls[2]["html"]
            .as_str()
            .unwrap()
            .contains("@teamone")
    );
    Ok(())
}

#[test]
fn telegram_hash_round_trips_in_config_but_is_redacted_in_output() -> Result<()> {
    let root = tempfile::tempdir()?;
    let legacy = core::EXAMPLE.replace("api_hash = \"\"\n", "");
    fs::write(Config::path(root.path()), legacy)?;
    let mut config = Config::load(root.path())?;
    assert!(config.telegram.api_hash.is_empty());
    config.telegram.api_id = 123456;
    let hash = "0123456789abcdef".repeat(2);
    config.telegram.api_hash.clone_from(&hash);
    config.save(root.path())?;
    let loaded = Config::load(root.path())?;
    assert_eq!(loaded.telegram.api_hash, hash);
    assert!(loaded.redacted_toml()?.contains("[ẩn]"));
    assert!(!loaded.redacted_toml()?.contains(&hash));
    assert!(!format!("{loaded:?}").contains(&hash));
    config.telegram.api_hash = "broken".into();
    assert!(config.save(root.path()).is_err());
    assert_eq!(Config::load(root.path())?.telegram.api_hash, hash);
    Ok(())
}

#[test]
fn rebrand_moves_default_data_and_rebases_profile_cache_and_media() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let base = fs::canonicalize(dir.path())?;
    let old = base.join("telegram-rs");
    let mut database = fixture(&old)?;
    let source = old.join("profiles/old.session");
    let mut config = Config::load(&old)?;
    config.telegram.profiles_directory = old.join("profiles").to_string_lossy().into();
    config.telegram.api_hash = "0123456789abcdef".repeat(2);
    config.save(&old)?;
    fs::create_dir_all(old.join("sessions"))?;
    let source = source.to_string_lossy().into_owned();
    database.execute(
        "UPDATE accounts SET source=?1,avatar=?2",
        params![source, old.join("avatar.png").to_string_lossy()],
    )?;
    let managed = |source: &str| {
        use sha2::{Digest, Sha256};
        format!("publisher-{:x}.session", Sha256::digest(source.as_bytes()))
    };
    fs::write(
        old.join("sessions").join(managed(&source)),
        b"publisher-session",
    )?;
    fs::write(old.join("sessions/report.session"), b"report-session")?;
    fs::write(old.join("layout.json"), b"old-layout")?;
    fs::write(old.join("avatar.png"), b"avatar")?;
    fs::create_dir_all(old.join("logs"))?;
    fs::write(old.join("logs/2026-12-09.log"), b"log")?;
    db::save_post(
        &mut database,
        None,
        &PostData {
            title: "Preserved".into(),
            preset: "plain".into(),
            media: vec![old.join("avatar.png").to_string_lossy().into()],
            ..Default::default()
        },
    )?;
    drop(database);

    let new = bg_pr3a::platform::data_directory(&base)?;
    assert_eq!(new, base.join("bg_pr3a"));
    assert!(!old.exists());
    assert_eq!(
        fs::read(new.join("sessions/report.session"))?,
        b"report-session"
    );
    assert_eq!(fs::read(new.join("logs/2026-12-09.log"))?, b"log");
    assert_eq!(fs::read(new.join("layout.json"))?, b"old-layout");
    assert_eq!(
        Config::load(&new)?.telegram.api_hash,
        config.telegram.api_hash
    );
    let db = db::connect(&new)?;
    let account = db::accounts(&db)?.remove(0);
    assert!(Path::new(&account.avatar).is_file());
    assert!(account.source.contains("bg_pr3a"));
    assert_eq!(
        fs::read(new.join("sessions").join(managed(&account.source)))?,
        b"publisher-session"
    );
    assert!(
        db::posts(&db)?
            .iter()
            .any(|(_, post, _)| post.media.iter().any(|path| Path::new(path).is_file()))
    );
    assert_eq!(bg_pr3a::platform::data_directory(&base)?, new);
    Ok(())
}

#[test]
fn backup_and_restore_exclude_credentials_and_preserve_posts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("app");
    let db = fixture(&root)?;
    let mut cfg = Config::load(&root)?;
    cfg.telegram.api_hash = "0123456789abcdef".repeat(2);
    cfg.save(&root)?;
    fs::create_dir_all(root.join("sessions"))?;
    fs::write(root.join("sessions/report.session"), b"test-session")?;
    let dest = dir.path().join("backup");
    drop(db);
    core::backup::backup(&root, &dest)?;
    assert!(!dest.join("sessions").exists());
    assert!(Config::load(&dest)?.telegram.api_hash.is_empty());
    let restored = dir.path().join("restored");
    core::backup::restore(&dest, &restored)?;
    assert_eq!(db::posts(&db::connect(&restored)?)?.len(), 1);
    assert!(core::backup::restore(&dest, &restored).is_err());
    assert!(root.join("sessions/report.session").is_file());
    Ok(())
}

#[test]
fn manual_runs_use_enabled_groups_and_recheck_enabled() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut cfg = Config::load(root.path())?;
    cfg.telegram.api_id = 123;
    cfg.telegram.api_hash = "0123456789abcdef0123456789abcdef".into();
    cfg.posts.default_preset = "plain".into();
    cfg.capture.enabled = false;
    cfg.campaign.groups_per_run = 1;
    let mut db = fixture(root.path())?;
    db.execute("INSERT INTO groups(id,input,peer,title,membership) VALUES (2,'https://t.me/teamtwo',-22,'Nhóm hai','member')", [])?;
    db::authorize(&mut db, 2, 31, "Thông báo nội bộ")?;
    db::List::Groups.reorder(&mut db, &[2, 1])?;
    db::save_post(
        &mut db,
        None,
        &PostData {
            title: "Bài 2".into(),
            content: "Nội dung 2".into(),
            preset: "plain".into(),
            ..Default::default()
        },
    )?;
    let review = core::daily::review(&mut db, &cfg)?;
    assert_eq!(review.plan.entries[0].peer, -22);
    assert!(core::daily::prepare(&mut db, &cfg).is_ok());
    drop(db);
    let mut db = db::connect(root.path())?;
    db::List::Accounts.enable(&mut db, &[31], false)?;
    let account = &db::accounts(&db)?[0];
    assert!(account.ready && !account.enabled);
    assert!(core::daily::prepare(&mut db, &cfg).is_err());
    db::List::Accounts.enable(&mut db, &[31], true)?;
    let _lock = core::lock(root.path())?;
    let first = core::daily::prepare(&mut db, &cfg)?;
    db::List::Groups.enable(&mut db, &[2], false)?;
    let mut telegram = Mock::default();
    core::run(root.path(), &mut db, &cfg, &mut telegram, first)?;
    assert!(telegram.calls.is_empty());
    let second = core::daily::prepare(&mut db, &cfg)?;
    assert_eq!(db::plan(&db, second)?.0.entries[0].peer, -21);
    db::authorize(&mut db, 1, 31, "Thông báo nội bộ đã duyệt")?;
    db::authorize(&mut db, 1, 31, "Phạm vi mới")?;
    assert!(core::daily::prepare(&mut db, &cfg).is_ok());
    Ok(())
}

#[test]
fn migration_adds_order_and_preserves_existing_records() -> Result<()> {
    let root = tempfile::tempdir()?;
    let db = rusqlite::Connection::open(root.path().join("state.db"))?;
    db.execute_batch(include_str!("../src/database/schema.sql"))?;
    db.execute_batch(include_str!("../src/database/report.sql"))?;
    db.execute_batch(
        "ALTER TABLE groups ADD COLUMN notes TEXT NOT NULL DEFAULT ''; PRAGMA user_version=3;",
    )?;
    db.execute(
        "INSERT INTO accounts(id,source,title,username,ready) VALUES (31,'old.session','Old','',0)",
        [],
    )?;
    db.execute("INSERT INTO groups(id,input,title,membership,notes) VALUES (9,'https://t.me/test','Nhóm cũ','member','Ghi chú')", [])?;
    drop(db);
    let mut db = db::connect(root.path())?;
    assert_eq!(db::accounts(&db)?[0].source, "old.session");
    assert!(!db::accounts(&db)?[0].enabled);
    assert_eq!(db::groups(&db)?[0].notes, "Ghi chú");
    let backup = rusqlite::Connection::open(root.path().join("state-before-schema-4-v3.db"))?;
    assert_eq!(
        backup.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
        3
    );
    assert_eq!(
        backup.query_row("SELECT notes FROM groups WHERE id=9", [], |r| r
            .get::<_, String>(0))?,
        "Ghi chú"
    );

    db::List::Groups.reorder(&mut db, &[9])?;
    drop(db);
    let db = db::connect(root.path())?;
    assert_eq!(db::List::Groups.order(&db)?, vec![9]);
    Ok(())
}

#[test]
fn reconcile_text_updates_existing_intent_without_resend() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cfg = Config::load(root.path())?;
    let mut db = fixture(root.path())?;
    let plan = core::preview(&db, &cfg, Utc::now())?;
    let run = db::save_plan(&db, &plan)?;
    let mut telegram = Mock::default();
    telegram.replies.push_back(Err("connection lost".into()));
    core::run(root.path(), &mut db, &cfg, &mut telegram, run)?;
    let (intent, _, peer) = core::uncertain_publications(&db)?[0];
    telegram.replies.push_back(Ok(json!({})));
    assert!(
        core::reconcile_publication(root.path(), &mut db, &cfg, &mut telegram, intent, 42).is_err()
    );
    telegram.replies.push_back(Ok(
        json!({"message":42,"sent":Utc::now(),"link":"https://t.me/teamone/42"}),
    ));
    core::reconcile_publication(root.path(), &mut db, &cfg, &mut telegram, intent, 42)?;
    assert!(core::uncertain_publications(&db)?.is_empty());
    assert_eq!(telegram.calls[1]["op"], "publication_check");
    assert_eq!(telegram.calls[2]["peer"], peer);
    assert_eq!(report::recent_publications(&db)?.len(), 1);
    Ok(())
}

#[test]
fn isolated_report_sends_album_and_reconciles_without_production_rows() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cfg = Config::load(root.path())?;
    let db = fixture(root.path())?;
    db.execute("INSERT INTO report_identity VALUES (1,79,'{}')", [])?;
    db.execute("INSERT INTO report_target VALUES (1,79,-45,'{}')", [])?;
    let images: Vec<_> = [10, 20]
        .into_iter()
        .map(|color| -> Result<_> {
            let name = root.path().join(format!("fixture-{color}.png"));
            fs::write(&name, core::png_bytes(2, 2, &[color; 12])?)?;
            Ok(name)
        })
        .collect::<Result<_>>()?;
    let mut telegram = Mock::default();
    telegram.replies.push_back(Err("connection lost".into()));
    let result = report::test_isolated(root.path(), &db, &cfg, &mut telegram, &images, "Album")?;
    assert_eq!(result.status, "uncertain");
    assert_eq!(
        telegram.calls[0]["html"][0]
            .as_str()
            .unwrap()
            .lines()
            .next(),
        Some("[TEST] Album")
    );
    assert_eq!(telegram.calls[0]["media"].as_array().unwrap().len(), 2);
    telegram.replies.push_back(Ok(json!({"messages":[42,43]})));
    let result = report::test_isolated(root.path(), &db, &cfg, &mut telegram, &images, "Album")?;
    assert_eq!(result.messages, [42, 43]);
    assert_eq!(telegram.calls[1]["op"], "report_check");
    assert_eq!(telegram.calls[1]["account"], 79);
    assert_eq!(telegram.calls[1]["peer"], -45);
    assert!(report::history(&db)?.is_empty());
    assert_eq!(
        db.query_row("SELECT count(*) FROM runs", [], |row| row
            .get::<_, usize>(0))?,
        0
    );
    assert!(root.path().join("tests/state.db").is_file());
    assert!(
        core::independent::capture(root.path(), &db, &cfg, 31, "https://t.me/teamone/42").is_err()
    );
    assert!(!root.path().join("tests/captures").exists());
    Ok(())
}

#[test]
fn composite_preserves_native_pixels_and_centers_short_row() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cfg = Config::default();
    let inputs = (0..5)
        .map(|i| {
            let path = root.path().join(format!("input-{i}.png"));
            fs::write(
                &path,
                core::png_bytes(900, 700, &vec![(i + 1) as u8; 900 * 700 * 3])?,
            )?;
            Ok((i, path))
        })
        .collect::<Result<Vec<_>>>()?;
    let out = root.path().join("composite.png");
    let result = core::compose(&inputs, &out, &cfg.capture)?;
    assert_eq!((result.width, result.height), (2700, 1400));
    assert_eq!(result.sources[0].x, 450);
    assert_eq!(result.sources[2].x, 0);
    assert_eq!(result.sources[2].y, 700);
    let image = image::open(out)?.into_rgb8();
    assert_eq!(image.get_pixel(449, 0).0, [0, 0, 0]);
    assert_eq!(image.get_pixel(450, 0).0, [1, 1, 1]);
    assert_eq!(image.get_pixel(2699, 1399).0, [5, 5, 5]);
    assert!(root.path().join("composite.json").exists());
    Ok(())
}

#[test]
fn workflow_resumes_from_evidence_without_republishing() -> Result<()> {
    use core::workflow::{self, Step};
    let root = tempfile::tempdir()?;
    let cfg = Config::load(root.path())?;
    let mut db = fixture(root.path())?;
    let run = db::save_plan(&db, &core::preview(&db, &cfg, Utc::now())?)?;
    let mut worker = Mock::default();
    worker
        .replies
        .push_back(Ok(json!({"message":901,"link":"https://t.me/teamone/901"})));
    let steps = workflow::advance(
        root.path(),
        &mut db,
        &cfg,
        &mut worker,
        run,
        Some(Step::Publish),
    )?;
    assert!(
        steps
            .iter()
            .any(|s| s.step == Step::Publish && s.state == "complete")
    );
    assert_eq!(worker.calls.len(), 1);
    let result = workflow::advance(
        root.path(),
        &mut db,
        &cfg,
        &mut worker,
        run,
        Some(Step::Capture),
    )?;
    assert!(
        result
            .iter()
            .any(|s| s.step == Step::Capture && s.state == "failed")
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM captures", [], |r| r.get::<_, i64>(0))?,
        0
    );
    let intent = db.query_row("SELECT id FROM publish_intents WHERE run=?", [run], |r| {
        r.get::<_, i64>(0)
    })?;
    let image = root.path().join("source.png");
    fs::write(
        &image,
        core::png_bytes(2, 2, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])?,
    )?;
    core::attach(root.path(), &db, &cfg, intent, &image)?;
    drop(db);
    let mut db = db::connect(root.path())?;
    let mut changed = cfg.clone();
    changed.capture.save_combined = false;
    workflow::advance(root.path(), &mut db, &changed, &mut worker, run, None)?;
    assert_eq!(db::plan(&db, run)?.1, "completed");
    assert_eq!(worker.calls.len(), 1);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM run_artifacts WHERE run=?",
            [run],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    workflow::advance(
        root.path(),
        &mut db,
        &changed,
        &mut worker,
        run,
        Some(Step::Compose),
    )?;
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM run_artifacts WHERE run=?",
            [run],
            |r| r.get::<_, i64>(0)
        )?,
        2
    );
    assert_eq!(worker.calls.len(), 1);
    Ok(())
}

#[test]
fn layouts_reflow_and_validate_custom_geometry() -> Result<()> {
    use core::layout::{self, Layout, Slot};
    for count in [0, 1, 2, 5, 12] {
        let placements = layout::slots(Layout::TwoThree, count, &[])?;
        assert_eq!(placements.len(), count);
        assert!(placements.iter().all(|slot| slot.valid()));
    }
    assert_eq!(Layout::TwoThree.rows(5), [2, 3]);
    assert_eq!(Layout::ThreeTwo.rows(5), [3, 2]);
    assert!(
        layout::slots(
            Layout::Custom,
            2,
            &[Slot {
                x: 0.,
                y: 0.,
                w: 1.,
                h: 1.
            }]
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn start_joins_only_the_ten_planned_public_groups_without_separate_join_grants() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut cfg = Config::load(root.path())?;
    cfg.telegram.api_id = 123;
    cfg.telegram.api_hash = "0123456789abcdef0123456789abcdef".into();
    cfg.posts.default_preset = "plain".into();
    cfg.capture.enabled = false;
    cfg.campaign.mode = core::Mode::SamePost;
    cfg.campaign.groups_per_run = 10;
    let mut db = fixture(root.path())?;
    db.execute("DELETE FROM group_permissions", [])?;
    db.execute("DELETE FROM groups", [])?;
    let list = (0..346)
        .map(|index| format!("@fixture{index:03}"))
        .collect::<Vec<_>>()
        .join("\n");
    core::membership::import(&mut db, &list)?;
    let preview = core::preview_daily(&db, &cfg, Utc::now())?;
    assert_eq!(preview.entries.len(), 10);
    assert!(preview.entries.iter().all(|entry| entry.peer == 0));
    assert_eq!(
        db.query_row("SELECT count(*) FROM membership_jobs", [], |row| row
            .get::<_, i64>(0))?,
        0
    );
    let run = core::workflow::prepare(&mut db, &cfg)?;
    let mut telegram = Mock::default();
    for index in 0..10 {
        let peer = -1001 - index;
        telegram
            .replies
            .push_back(Ok(json!({"state":"not_joined","peer":peer})));
        telegram
            .replies
            .push_back(Ok(json!({"state":"joined","peer":peer})));
        telegram.replies.push_back(Ok(json!({"message":index+10,"messages":[index+10],"link":format!("https://t.me/fixture{index:03}/{}",index+10),"sent":"2026-12-10T10:20:30Z"})));
    }
    let state = core::workflow::advance(root.path(), &mut db, &cfg, &mut telegram, run, None)?;
    assert_eq!(state[1].state, "complete");
    for (index, calls) in telegram.calls.chunks_exact(3).enumerate() {
        assert_eq!(calls[0]["link"], format!("https://t.me/fixture{index:03}"));
        assert_eq!(calls[1]["op"], "membership_join");
        assert_eq!(calls[2]["op"], "publish");
    }
    assert_eq!(telegram.calls.len(), 30);
    assert_eq!(
        db.query_row("SELECT count(*) FROM publish_results", [], |r| r
            .get::<_, i64>(0))?,
        10
    );
    assert!(
        db::plan(&db, run)?
            .0
            .entries
            .iter()
            .all(|entry| entry.peer < 0)
    );
    assert_eq!(
        report::publications(&db, &cfg, None, Some(run))?[0].account,
        "Publisher"
    );
    Ok(())
}

#[test]
fn start_joins_private_invites_without_an_app_grant() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut cfg = Config::load(root.path())?;
    cfg.telegram.api_id = 123;
    cfg.telegram.api_hash = "0123456789abcdef0123456789abcdef".into();
    cfg.posts.default_preset = "plain".into();
    cfg.capture.enabled = false;
    let mut db = fixture(root.path())?;
    db.execute("DELETE FROM group_permissions", [])?;
    db.execute("DELETE FROM groups", [])?;
    core::membership::import(&mut db, "https://t.me/+PrivateFixture")?;
    let run = core::workflow::prepare(&mut db, &cfg)?;
    let mut telegram = Mock::default();
    telegram
        .replies
        .push_back(Ok(json!({"state":"unresolved"})));

    telegram.replies.push_back(Err(bg_pr3a::ipc::Rejection {
        code: "pending".into(),
        seconds: None,
    }
    .into()));
    core::workflow::advance(root.path(), &mut db, &cfg, &mut telegram, run, None)?;

    assert_eq!(telegram.calls.len(), 2);
    assert_eq!(telegram.calls[1]["op"], "membership_join");
    assert_eq!(telegram.calls[0]["op"], "membership_check");
    assert_eq!(
        db.query_row("SELECT count(*) FROM publish_intents", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn old_membership_snapshot_is_archived_without_granting_or_resetting_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let db = db::connect(root.path())?;
    db.execute_batch("DROP TABLE publish_stage; ALTER TABLE publish_results DROP COLUMN messages; PRAGMA user_version=6;")?;
    let until = Utc::now().timestamp() + 240;
    db.execute(
        "INSERT INTO membership_jobs VALUES(1,'rate_limited',?)",
        [until],
    )?;
    db.execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<5)
        INSERT INTO accounts(id,source,title,username) SELECT x,'fixture'||x,'Publisher','' FROM n;
        WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<346)
        INSERT INTO groups(input,title,membership) SELECT 'https://t.me/group'||x,'','unverified' FROM n;
        INSERT INTO membership_pairs(job,account,input,authorized) SELECT 1,a.id,g.input,0 FROM accounts a CROSS JOIN groups g;
        INSERT INTO group_join_permissions SELECT a.id,g.input,1 FROM accounts a CROSS JOIN groups g;")?;
    drop(db);
    let db = db::connect(root.path())?;
    assert!(root.path().join("state-before-schema-7-v6.db").is_file());
    assert_eq!(
        core::membership::latest(&db)?.unwrap().state,
        "legacy_closed"
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM membership_pairs WHERE authorized=0",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1730
    );
    assert!(core::blocked(&db)?);
    assert_eq!(
        db.query_row(
            "SELECT value FROM runtime WHERE key='flood_until'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        until
    );
    Ok(())
}

#[test]
fn daily_ab_rotates_accounts_and_templates_without_consuming_preview() -> Result<()> {
    use core::MessagePool::{A, B};
    let root = tempfile::tempdir()?;
    let mut db = fixture(root.path())?;
    let mut cfg = Config::load(root.path())?;
    cfg.posts.daily_ab = true;
    cfg.campaign.groups_per_run = 5;
    for id in 32..=35 {
        db.execute(
            "INSERT INTO accounts(id,source,title,username) VALUES (?1,?1,?1,'')",
            [id],
        )?;
        db.execute(
            "INSERT INTO groups(input,title,membership) VALUES (?1,?1,'unverified')",
            [format!("https://t.me/group{id}")],
        )?;
    }
    assert!(core::preview_daily(&db, &cfg, Utc::now()).is_err());
    for pool in [A, B] {
        for n in 1..=4 {
            db::save_post(
                &mut db,
                None,
                &PostData {
                    pool: Some(pool),
                    preset: "plain".into(),
                    content: format!("{} {n}", pool.label()),
                    ..Default::default()
                },
            )?;
        }
    }
    let mut counts = std::collections::BTreeMap::new();
    let mut versions = std::collections::BTreeSet::new();
    let start = Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
    for day in 0..5 {
        let now = start + chrono::Duration::days(day);
        let plan = core::preview_daily(&db, &cfg, now)?;
        assert_eq!(plan.entries.len(), 5);
        assert_eq!(
            plan.entries.iter().filter(|e| e.preset == "Hệ A").count(),
            2
        );
        assert_eq!(
            serde_json::to_value(&plan)?,
            serde_json::to_value(core::preview_daily(&db, &cfg, now)?)?
        );
        for entry in plan.entries {
            assert!(entry.rendered.text.starts_with(&entry.preset));
            versions.insert(entry.version);
            *counts.entry(entry.account).or_insert(0) += usize::from(entry.preset == "Hệ A");
        }
    }
    assert_eq!(counts.len(), 5);
    assert!(counts.values().all(|n| *n == 2));
    assert_eq!(versions.len(), 8);
    for pool in [core::MessagePool::C, core::MessagePool::D] {
        db::save_post(
            &mut db,
            None,
            &PostData {
                pool: Some(pool),
                preset: "plain".into(),
                content: pool.label(),
                ..Default::default()
            },
        )?;
    }
    let mut totals = [0; 4];
    for day in 0..7 {
        for entry in core::preview_daily(&db, &cfg, start + chrono::Duration::days(day))?.entries {
            let index = core::MessagePool::ALL
                .iter()
                .position(|pool| pool.label() == entry.preset)
                .unwrap();
            totals[index] += 1;
        }
    }
    assert_eq!(totals, [10, 15, 5, 5]);
    cfg.posts.enabled_pools = vec![false, false, true, false];
    assert!(
        core::preview_daily(&db, &cfg, start)?
            .entries
            .iter()
            .all(|entry| entry.preset == "Hệ C")
    );
    cfg.posts.enabled_pools = vec![false; 4];
    assert!(core::preview_daily(&db, &cfg, start).is_err());
    cfg.posts.message = Some("Tin riêng".into());
    assert!(
        core::preview_daily(&db, &cfg, start)?
            .entries
            .iter()
            .all(|e| e.rendered.text == "Tin riêng")
    );
    Ok(())
}

#[test]
fn batch_invalid_destinations_keep_assignment() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut cfg = Config::load(root.path())?;
    cfg.telegram.api_id = 123;
    cfg.telegram.api_hash = "0123456789abcdef0123456789abcdef".into();
    cfg.capture.enabled = false;
    cfg.campaign.groups_per_run = 1;
    cfg.posts.daily_ab = true;
    cfg.posts.enabled_pools = vec![false, false, false, false, true];
    cfg.posts.pool_weights.push(1);
    let mut db = fixture(root.path())?;
    db.execute("DELETE FROM group_permissions", [])?;
    db.execute("DELETE FROM groups", [])?;
    core::membership::import(&mut db, "@fixture001\n@fixture002\n@fixture003")?;
    db::save_post(
        &mut db,
        None,
        &PostData {
            pool: Some(core::MessagePool::at(4)),
            preset: "plain".into(),
            content: "hello".into(),
            ..Default::default()
        },
    )?;
    let run = core::workflow::prepare(&mut db, &cfg)?;
    let original = db::plan(&db, run)?.0.entries.remove(0);
    let mut tg = Mock::default();
    for code in ["bad_link", "not_group"] {
        tg.replies.push_back(Err(Rejection {
            code: code.into(),
            seconds: None,
        }
        .into()));
    }
    tg.replies
        .push_back(Ok(json!({"state":"joined","peer":-1003})));
    tg.replies.push_back(Ok(json!({"message":10,"messages":[10],"link":"https://t.me/fixture003/10","sent":"2026-12-10T10:20:30Z"})));
    core::workflow::advance(root.path(), &mut db, &cfg, &mut tg, run, None)?;
    let new = db::plan(&db, run)?.0.entries.remove(0);
    assert_eq!(
        (new.account, new.version, new.peer, new.preset.as_str()),
        (original.account, original.version, -1003, "Hệ E")
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM groups WHERE enabled=0", [], |r| r
            .get::<_, usize>(
            0
        ))?,
        2
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM publish_results", [], |r| r
            .get::<_, usize>(0))?,
        1
    );
    Ok(())
}
