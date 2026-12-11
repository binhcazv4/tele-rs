use bg_pr3a::{
    Result,
    core::membership as groups,
    database,
    ipc::{Rejection, Telegram},
};
use rusqlite::params;
use serde_json::{Value, json};

fn account(db: &rusqlite::Connection, id: i64, enabled: bool) -> Result<()> {
    db.execute(
        "INSERT INTO accounts(id,source,title,username,enabled) VALUES (?1,?2,'Test','',?3)",
        params![id, format!("fixture-{id}"), enabled],
    )?;
    Ok(())
}

struct Mock<F>(F);
impl<F: FnMut(Value) -> Result<Value>> Telegram for Mock<F> {
    fn call(&mut self, req: Value) -> Result<Value> {
        if req["op"] == "ping" {
            return Ok(json!({"membership_protocol":1}));
        }
        (self.0)(req)
    }
}

#[test]
fn mixed_import_300_keeps_delimiters_case_and_existing_rows() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = database::connect(root.path())?;
    let input = (0..295)
        .map(|id| format!("@Group{id}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\nHTTPS://t.me/GROUP1/42; t.me/group1\nhttps://t.me/+CaseAa\nhttps://t.me/joinchat/caseaa\nhttps://example.invalid/group";
    let first = groups::import(&mut db, &input)?;
    assert_eq!(
        (
            first.total,
            first.added,
            first.duplicate,
            first.invalid.len()
        ),
        (300, 297, 2, 1)
    );
    db.execute(
        "UPDATE groups SET enabled=0,notes='keep' WHERE input='https://t.me/group1'",
        [],
    )?;
    let second = groups::import(&mut db, &input)?;
    assert_eq!(
        (second.added, second.existing, second.unresolved),
        (0, 297, 297)
    );
    assert_eq!(
        db.query_row("SELECT notes FROM groups WHERE enabled=0", [], |r| r
            .get::<_, String>(0))?,
        "keep"
    );
    Ok(())
}

#[test]
fn enabled_scope_aliases_and_pending_members_are_deduplicated() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = database::connect(root.path())?;
    for (id, enabled) in [(1, true), (2, true), (3, false), (4, true)] {
        account(&db, id, enabled)?;
    }
    db.execute("INSERT INTO report_identity VALUES(1,4,'{}')", [])?;
    groups::import(&mut db, "@first @alias @disabled @same_title")?;
    db.execute(
        "UPDATE groups SET enabled=0 WHERE input LIKE '%disabled'",
        [],
    )?;
    let reviewed = groups::scope(&db)?;
    assert_eq!(
        (
            reviewed.accounts.len(),
            reviewed.inputs.len(),
            reviewed.missing
        ),
        (2, 3, 6)
    );
    groups::approve(&mut db, &reviewed)?;
    let mut joins = 0;
    let mut api = Mock(|req: Value| {
        assert!(matches!(req["account"].as_i64(), Some(1 | 2)));
        let link = req["link"].as_str().unwrap();
        assert!(!link.ends_with("disabled"));
        let peer = if link.ends_with("same_title") {
            -30
        } else {
            -20
        };
        if req["op"] == "membership_join" {
            assert_eq!(req["account"], 2);
            joins += 1;
            return Err(Rejection {
                code: "pending".into(),
                seconds: None,
            }
            .into());
        }
        Ok(
            json!({"peer":peer,"title":"Same","state":if req["account"]==1 {"joined"} else {"not_joined"}}),
        )
    });
    groups::run(&mut db, &mut api, || {})?;
    groups::run(&mut db, &mut api, || {})?;
    assert_eq!(joins, 2);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM groups WHERE peer IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        2
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM group_memberships", [], |r| r
            .get::<_, i64>(0))?,
        4
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM group_permissions", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn floodwait_resume_uncertain_and_revocation_never_resend() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = database::connect(root.path())?;
    account(&db, 1, true)?;
    groups::import(&mut db, "@first @second")?;
    let scope = groups::scope(&db)?;
    groups::approve(&mut db, &scope)?;
    let observer = database::connect(root.path())?;
    let mut joined_calls = 0;
    let mut flooded = false;
    let mut api = Mock(|req: Value| {
        let first = req["link"].as_str().unwrap().ends_with("first");
        let peer = if first { -10 } else { -11 };
        if req["op"] == "membership_join" {
            joined_calls += 1;
            if !flooded {
                flooded = true;
                return Err(Rejection {
                    code: "flood_wait".into(),
                    seconds: Some(60),
                }
                .into());
            }
            return Err(Rejection {
                code: "connection".into(),
                seconds: None,
            }
            .into());
        }
        if !first {
            observer.execute(
                "DELETE FROM group_join_permissions WHERE input LIKE '%second'",
                [],
            )?;
        }
        Ok(json!({"peer":peer,"state":"not_joined"}))
    });
    groups::run(&mut db, &mut api, || {})?;
    assert_eq!(groups::latest(&db)?.unwrap().state, "rate_limited");
    assert!(groups::run(&mut db, &mut api, || {}).is_err());
    db.execute("UPDATE runtime SET value=0 WHERE key='flood_until'", [])?;
    db.execute("UPDATE membership_jobs SET blocked_until=0", [])?;
    groups::run(&mut db, &mut api, || {})?;
    groups::run(&mut db, &mut api, || {})?;
    assert_eq!(joined_calls, 2);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM group_memberships WHERE state='uncertain'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    Ok(())
}
