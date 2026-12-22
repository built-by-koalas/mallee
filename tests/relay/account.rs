//! Accounts, organizations, devices and thread membership as the apps' screens use them.
use super::live_api::{route, scripted};
use super::ui::{ATTACK, controls};
use super::*;
use mallee::relay::ui::{
    AccountInfo, Name, Names, OrgAction, Role, ShareWith, has_local_relay, pin_remote, probe_remote, probe_remote_over,
    remotes, sign_in_over, sign_up_over, signed_in, unpin_remote,
};
use std::cell::RefCell;

/// A person with a verified first device who is in no organization.
fn person(s: &Server, name: &str) -> Client {
    Server::signup(s.path(), name)
}
fn change(c: &Client, s: &Server, change: OrgAction) -> Result<(), String> {
    c.session.change_org_over(c.root(), "lab", change, &route(s))
}
fn share(name: &str) -> OrgAction {
    OrgAction::ThreadShare { thread: "l".into(), kind: ShareWith::Account, target: name.into() }
}
fn me(c: &Client) -> AccountInfo {
    c.session.account_info(c.root())
}

#[test]
fn a_probe_writes_nothing_and_only_a_compared_origin_is_pinned() {
    let s = Server::new();
    let home = tempfile::tempdir().unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!has_local_relay(home.path()));
    // Nobody without a relay is asked about the keychain, and asking creates nothing.
    assert!(signed_in(home.path()).unwrap().is_none());
    let found = probe_remote_over("koalas", "relay@box", &route(&s)).unwrap();
    assert_eq!(found.origin, s.ada.credentials()["origin"].as_str().unwrap());
    assert!(std::fs::read_dir(home.path()).unwrap().next().is_none(), "a probe wrote something");
    pin_remote(home.path(), &found).unwrap();
    assert!(has_local_relay(home.path()));
    assert_eq!(remotes(home.path()).unwrap(), std::slice::from_ref(&found));
    assert!(pin_remote(home.path(), &found).unwrap_err().contains("exists"));
    unpin_remote(home.path(), "koalas").unwrap();
    assert!(remotes(home.path()).unwrap().is_empty());
    for target in ["-oProxyCommand=true", "a b", ""] {
        assert!(probe_remote("koalas", target).unwrap_err().contains("SSH destination"));
    }
}

#[test]
fn a_member_sees_their_own_devices_and_an_admin_sees_everyones_with_groups_gathered() {
    let s = Server::new();
    let bo = s.register("bo");
    for g in ["core", "mac"] {
        change(&s.ada, &s, OrgAction::GroupCreate { group: g.into() }).unwrap();
    }
    for name in ["ada", "bo"] {
        change(&s.ada, &s, OrgAction::GroupAdd { group: "core".into(), account: name.into() }).unwrap();
    }
    let all = s.ada.session.org_over(s.ada.root(), "lab", &route(&s)).unwrap();
    assert_eq!(all.role, Role::Owner);
    let roles: Vec<_> = all.members.iter().map(|m| (&*m.name, m.role)).collect();
    assert_eq!(roles, [("ada", Role::Owner), ("bo", Role::Member)]);
    let groups: Vec<_> = all.groups.iter().map(|g| (&*g.name, g.members.len())).collect();
    assert_eq!(groups, [("core", 2), ("mac", 0)]);
    let own = bo.session.org_over(bo.root(), "lab", &route(&s)).unwrap();
    assert_eq!(own.role, Role::Member);
    assert!(own.members.is_empty());
    assert!(own.devices.iter().all(|d| &*d.name == "bo" && d.fingerprint == Some(bo.fingerprint())));
    assert_eq!(own.threads.iter().map(|t| &*t.name).collect::<Vec<_>>(), ["l"]);
    let log = s.ada.session.org_audit_over(s.ada.root(), "lab", &route(&s)).unwrap();
    let told: Vec<_> = log.iter().take(3).map(|r| (r.actor.as_deref().unwrap(), r.what.as_str())).collect();
    assert_eq!(told, [("ada", "added bo to #core"), ("ada", "added ada to #core"), ("ada", "created #mac")]);
    assert!(bo.session.org_audit_over(bo.root(), "lab", &route(&s)).is_err());
    // Without a name it is a short ID, never a guess.
    let (ada_id, bo_id) = (me(&s.ada).account, me(&bo).account);
    let mut names = Names::new(&me(&bo));
    assert_eq!((names.who(&bo_id), names.who(&ada_id)), ("bo".into(), format!("account {}…", &ada_id[..4])));
    let known = bo.session.thread_names_over(bo.root(), "lab/l", &route(&s)).unwrap();
    names.learn(known.into_iter().map(|(id, name)| (id, Some(name))));
    assert_eq!((names.who(&bo_id), names.who(&ada_id)), ("bo".into(), "ada".into()));
}

#[test]
fn two_accounts_with_one_name_never_read_as_one() {
    let s = Server::new();
    let ada = me(&s.ada);
    let mut names = Names::new(&ada);
    let learn = |names: &mut Names, id: &str, name: &str| names.learn([(id.to_owned(), Name::new(name))]);
    learn(&mut names, "b2aa", "bo");
    assert_eq!(names.who("b2aa"), "bo");
    // The relay picks the IDs too, here alike for as long as it can.
    let (one, two) = (format!("{}1", "c".repeat(31)), format!("{}2", "c".repeat(31)));
    learn(&mut names, &one, "cy");
    learn(&mut names, &two, "cy");
    assert_eq!((names.who(&one), names.who(&two)), (format!("cy ({one}…)"), format!("cy ({two}…)")));
    // Nor as the person, whatever the relay calls them.
    learn(&mut names, "d3dddd", "ada");
    learn(&mut names, &ada.account, "mallory");
    assert_eq!(names.who("d3dddd"), "ada (d3dd…)");
    assert_eq!(names.who(&ada.account), format!("ada ({}…)", &ada.account[..4]));
    assert!(Name::new("you").is_none() && Name::new("").is_none() && Name::new("your").is_some());
    // Two without a name are two as well, and one met again keeps the name it had.
    let (three, four) = ("f5f5f5f5a", "f5f5f5f5b");
    learn(&mut names, three, "");
    learn(&mut names, four, "");
    learn(&mut names, "b2aa", "");
    assert_ne!(names.who(three), names.who(four));
    assert_eq!(names.who("b2aa"), "bo");
    // What is no ID has no part of it shown, met or not.
    for id in ["", ATTACK, "you", &"a".repeat(33)] {
        learn(&mut names, id, "");
        assert_eq!(names.who(id), "an unknown account");
    }
}

#[test]
fn nothing_a_hostile_relay_says_reaches_a_screen_raw() {
    let s = Server::new();
    s.register("bo");
    change(&s.ada, &s, OrgAction::GroupCreate { group: "core".into() }).unwrap();
    change(&s.ada, &s, OrgAction::GroupAdd { group: "core".into(), account: "bo".into() }).unwrap();
    let cy = person(&s, "cy");
    change(&s.ada, &s, OrgAction::Invite { account: "cy".into() }).unwrap();
    change(&cy, &s, OrgAction::Accept {}).unwrap();
    let device = cy.session.device().unwrap();
    change(&s.ada, &s, OrgAction::Approve { account: "cy".into(), device }).unwrap();
    change(&s.ada, &s, share("cy")).unwrap();
    let invite = Membership::Invite { org: "lab", thread: "l", account: "cy", fingerprint: &cy.fingerprint() };
    s.ada.membership(s.path(), invite).unwrap();
    // Whoever runs the relay writes what they like.
    let bad = |name: &str| format!("{name}{ATTACK}");
    for name in ["bo", "cy"] {
        s.db().execute("UPDATE accounts SET name=?1 WHERE name=?2", [&bad(name), name]).unwrap();
    }
    let (ada, root) = (&s.ada.session, s.ada.root());
    let org = ada.org_over(root, "lab", &route(&s)).unwrap();
    let people = ada.thread_people_over(root, "lab/l", &route(&s)).unwrap();
    let audit = ada.org_audit_over(root, "lab", &route(&s)).unwrap();
    // Beside the app's own words only a plain name will do.
    let names = org.members.iter().map(|m| &*m.name).chain(org.devices.iter().map(|d| &*d.name));
    assert_eq!(names.collect::<Vec<_>>(), ["ada", "ada"]);
    assert!(org.groups.iter().all(|g| g.members.is_empty()));
    // The invited device still shows, by its fingerprint.
    let invited = &people.invited[0];
    assert_eq!((&invited.name, &*invited.device.account, &invited.device.fingerprint), (&None, "", &cy.fingerprint()));
    assert!(audit.iter().any(|a| a.actor.is_none()));
    for said in audit.iter().map(|a| &a.what) {
        assert!(!controls(said) && !said.contains('\n'), "{said:?}");
    }
    let known = ada.thread_names_over(root, "lab/l", &route(&s)).unwrap();
    assert_eq!(known.into_values().map(|n| n.to_string()).collect::<Vec<_>>(), ["ada"]);
    // An answer that makes no sense is told in our words, not in its own.
    let answers = format!("exec 3<&0; \"$1\" relay serve --stdio </dev/null | head -n 1; cat <<'END'\n{}\nEND\ncat <&3 >/dev/null", {
        json!({ "op": ATTACK, "error": ATTACK })
    });
    let error = ada.org_over(root, "lab", &scripted(&s, &answers)).unwrap_err();
    assert_eq!(error, "invalid relay response");
}

#[test]
fn an_acceptance_nobody_signed_lets_nobody_in_and_shows_nothing_of_itself() {
    let s = Server::new();
    let bo = person(&s, "bo");
    change(&s.ada, &s, OrgAction::Invite { account: "bo".into() }).unwrap();
    change(&bo, &s, OrgAction::Accept {}).unwrap();
    let device = bo.session.device().unwrap();
    change(&s.ada, &s, OrgAction::Approve { account: "bo".into(), device }).unwrap();
    change(&s.ada, &s, share("bo")).unwrap();
    let (org, thread, a, b) = ("lab", "l", s.ada.fingerprint(), bo.fingerprint());
    s.ada.membership(s.path(), Membership::Invite { org, thread, account: "bo", fingerprint: &b }).unwrap();
    bo.membership(s.path(), Membership::Accept { org, thread, issuer_fingerprint: &a }).unwrap();
    let invited = || s.ada.session.thread_people_over(s.ada.root(), "lab/l", &route(&s)).unwrap().invited.remove(0);
    let id = me(&bo).account;
    assert_eq!((invited().accepted, invited().device.account), (true, id.clone()));
    // Whoever runs the relay puts words, or another account, where the ID was. The fingerprint they send agrees.
    for forged in [format!("Approved by the owner{ATTACK}"), "f".repeat(32)] {
        let forged = serde_json::to_string(&forged).unwrap();
        let swap = "UPDATE thread_invites SET invite=replace(invite,?1,?2), acceptance=replace(acceptance,?1,?2)";
        s.db().execute(swap, [&format!("\"{id}\""), &forged]).unwrap();
        let shown = invited();
        assert_eq!((shown.accepted, &*shown.device.account), (false, ""), "{forged}");
        s.db().execute(swap, [&forged, &format!("\"{id}\"")]).unwrap();
    }
    assert!(invited().accepted);
}

#[test]
fn a_member_learns_names_only_for_the_people_in_a_thread_they_may_read() {
    let s = Server::new();
    let (bo, cy) = (s.register("bo"), s.register("cy"));
    let names = |c: &Client, log: &str| c.session.thread_names_over(c.root(), log, &route(&s));
    let known = |c: &Client| {
        let mut known: Vec<_> = names(c, "lab/l").unwrap().into_values().map(|n| n.to_string()).collect();
        known.sort();
        known
    };
    assert_eq!(known(&bo), ["ada", "bo", "cy"]);
    // Access alone puts nobody in the signed membership, so nobody is told of it.
    let dee = person(&s, "dee");
    change(&s.ada, &s, OrgAction::Invite { account: "dee".into() }).unwrap();
    change(&dee, &s, OrgAction::Accept {}).unwrap();
    change(&s.ada, &s, share("dee")).unwrap();
    assert_eq!(known(&bo), ["ada", "bo", "cy"]);
    // Out of the thread: no names for them, and their old posts keep one for the rest.
    let unshare = OrgAction::ThreadUnshare { thread: "l".into(), kind: ShareWith::Account, target: "cy".into() };
    change(&s.ada, &s, unshare).unwrap();
    assert!(names(&cy, "lab/l").is_err());
    assert_eq!(known(&bo), ["ada", "bo", "cy"]);
    // An owner's role is not enough either.
    change(&bo, &s, OrgAction::ThreadCreate { thread: "own".into() }).unwrap();
    assert!(names(&s.ada, "lab/own").is_err() && names(&bo, "lab/own").unwrap().is_empty());
}

#[test]
fn a_new_device_joins_by_its_full_fingerprint_and_the_kit_is_shown_once_and_typed_back() {
    let s = Server::new();
    let result = run(s.path(), &["signup", "cy", "--password-stdin"], PASSWORD.as_bytes());
    assert!(result.status.success());
    let first = Client::login(s.path(), "cy");
    let devices = |c: &Client| c.session.own_devices_over(c.root(), &route(&s)).unwrap();
    assert!(devices(&first).is_empty());
    let shown = RefCell::new(Vec::new());
    let init = |reply: &dyn Fn(&str) -> String| {
        let fp = first.fingerprint();
        let prompt = |p: Prompt<'_>| match p {
            Prompt::Save(kit) => {
                shown.borrow_mut().push(kit.to_owned());
                Ok(reply(kit).into())
            }
            _ => Err("unexpected prompt".into()),
        };
        first.session.change_devices_over(first.root(), Roster::Init(&fp), prompt, &route(&s))
    };
    let error = init(&|_| "not the kit".into()).unwrap_err();
    assert!(error.contains("Nothing changed") && !error.contains(&shown.borrow()[0]), "{error}");
    assert!(devices(&first).is_empty());
    init(&|kit| kit.into()).unwrap();
    assert_eq!(shown.borrow().len(), 2);
    let second = Client::login(s.path(), "cy");
    let none = |_: Prompt<'_>| Err("unexpected prompt".to_owned());
    let (a, b) = (first.fingerprint(), second.fingerprint());
    second.session.change_devices_over(second.root(), Roster::Request(&a), none, &route(&s)).unwrap();
    assert_eq!(devices(&first).len(), 1, "a request alone adds nothing");
    let wrong = "0".repeat(64);
    assert!(first.session.change_devices_over(first.root(), Roster::Approve(&wrong), none, &route(&s)).is_err());
    first.session.change_devices_over(first.root(), Roster::Approve(&b), none, &route(&s)).unwrap();
    let mut listed: Vec<_> = devices(&first).into_iter().map(|d| (d.fingerprint, d.current)).collect();
    listed.sort();
    let mut expected = vec![(a, true), (b.clone(), false)];
    expected.sort();
    assert_eq!(listed, expected);
    first.session.change_devices_over(first.root(), Roster::Retire(&b), none, &route(&s)).unwrap();
    assert_eq!(devices(&first).len(), 1);
}

#[test]
fn a_shared_thread_waits_until_the_device_is_let_in() {
    let s = Server::new();
    let bo = person(&s, "bo");
    let refresh = || bo.session.refresh_over(bo.root(), None, &route(&s)).unwrap();
    let invite = || bo.session.thread_invite_over(bo.root(), "lab/l", &route(&s)).unwrap();
    change(&s.ada, &s, OrgAction::Invite { account: "bo".into() }).unwrap();
    let row = &refresh().orgs[0];
    assert_eq!((&*row.org, row.role, row.approved), ("lab", None, false));
    change(&bo, &s, OrgAction::Accept {}).unwrap();
    let device = bo.session.device().unwrap();
    change(&s.ada, &s, OrgAction::Approve { account: "bo".into(), device }).unwrap();
    change(&s.ada, &s, share("bo")).unwrap();
    let step = |c: &Client, m: Membership<'_>| c.session.change_thread_over(c.root(), m, &route(&s));
    // Bo's own thread is readable at once and must not hide the one that waits.
    change(&bo, &s, OrgAction::ThreadCreate { thread: "own".into() }).unwrap();
    step(&bo, Membership::Init { org: "lab", thread: "own" }).unwrap();
    let seen = refresh();
    assert_eq!(seen.waiting, ["lab/l"]);
    assert!(seen.index.threads.iter().all(|t| t.verified == (t.log == "lab/own")));
    assert_eq!(seen.readable, ["lab/l", "lab/own"]);
    assert!(invite().is_none());
    let (a, b) = (s.ada.fingerprint(), bo.fingerprint());
    let (org, thread) = ("lab", "l");
    step(&s.ada, Membership::Invite { org, thread, account: "bo", fingerprint: &b }).unwrap();
    assert_eq!(invite().unwrap().issuer.fingerprint, a);
    step(&bo, Membership::Accept { org, thread, issuer_fingerprint: &a }).unwrap();
    let people = || s.ada.session.thread_people_over(s.ada.root(), "lab/l", &route(&s)).unwrap();
    let before = people();
    assert_eq!((before.epoch, before.members.len(), before.members[0].you), (1, 1, true));
    assert!(before.invited[0].accepted && before.invited[0].device.fingerprint == b);
    step(&s.ada, Membership::Rotate { org, thread }).unwrap();
    assert_eq!((people().epoch, people().members.len(), people().invited.len()), (2, 2, 0));
    let seen = refresh();
    assert!(seen.waiting.is_empty());
    assert!(seen.index.threads.iter().any(|t| t.log == "lab/l" && t.verified && !t.frozen));
}

#[test]
fn a_member_can_leave_a_thread_but_not_take_anyone_else_out() {
    let s = Server::new();
    let bo = s.register("bo");
    let cam = s.register("cam");
    let unshare = |name: &str| OrgAction::ThreadUnshare {
        thread: "l".into(),
        kind: ShareWith::Account,
        target: name.into(),
    };
    let access = |c: &Client| {
        c.session.org_over(c.root(), "lab", &route(&s)).unwrap().threads.iter().any(|t| &*t.name == "l" && t.access)
    };
    assert!(change(&bo, &s, unshare("cam")).is_err());
    assert!(change(&bo, &s, OrgAction::Remove { account: "bo".into() }).is_err());
    assert!(access(&cam) && access(&bo));
    bo.session.leave_thread_over(bo.root(), "lab/l", &route(&s)).unwrap();
    assert!(access(&cam) && !access(&bo));
    // A group's grant is not Cam's to give up, and leaving says so instead of claiming it worked.
    change(&s.ada, &s, OrgAction::GroupCreate { group: "core".into() }).unwrap();
    change(&s.ada, &s, OrgAction::GroupAdd { group: "core".into(), account: "cam".into() }).unwrap();
    let group = OrgAction::ThreadShare { thread: "l".into(), kind: ShareWith::Group, target: "core".into() };
    change(&s.ada, &s, group).unwrap();
    let error = cam.session.leave_thread_over(cam.root(), "lab/l", &route(&s)).unwrap_err();
    assert!(error.contains("through a group"), "{error}");
    assert!(access(&cam));
}

#[test]
#[ignore = "requires an unlocked native keychain, uses a disposable temporary data root"]
fn signing_in_keeps_one_session_with_its_keys_and_signing_out_forgets_it() {
    use std::os::unix::fs::PermissionsExt;
    struct Root(tempfile::TempDir);
    impl Drop for Root {
        fn drop(&mut self) {
            let data = self.0.path().parent().unwrap();
            let _ = relay(data).args(["logout", "--local", "--forget-all-devices"]).output();
        }
    }
    let s = Server::new();
    let data = tempfile::tempdir().unwrap();
    let root = Root(tempfile::Builder::new().prefix("mallee").rand_bytes(0).tempdir_in(data.path()).unwrap());
    let home = root.0.path();
    std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700)).unwrap();
    let password = zeroize::Zeroizing::new(PASSWORD.to_owned());
    let wrong = zeroize::Zeroizing::new("some other long password".to_owned());
    sign_up_over("dee", &password, &route(&s)).unwrap();
    let error = sign_in_over(home, "dee", &wrong, &route(&s)).err().unwrap();
    assert!(error.contains("refused") && !error.contains(wrong.as_str()), "{error}");
    let found = probe_remote_over("koalas", "relay@box", &route(&s)).unwrap();
    pin_remote(home, &found).unwrap();
    let session = sign_in_over(home, "dee", &password, &route(&s)).unwrap();
    let info = session.account_info(home);
    assert_eq!((&*info.name, info.remote.as_deref()), ("dee", Some("koalas")));
    assert!(info.fingerprint.is_some());
    let again = signed_in(home).unwrap().unwrap();
    assert_eq!(again.account_info(home), info);
    assert!(sign_in_over(home, "dee", &password, &route(&s)).err().unwrap().contains("already signed in"));
    session.sign_out_over(home, &route(&s)).unwrap();
    assert!(signed_in(home).unwrap().is_none());
}

#[test]
fn a_session_whose_pin_is_gone_is_not_taken_for_this_machines_own_relay() {
    let (s, other) = (Server::new(), Server::new());
    let here = |server: &Server| server.path().join("mallee");
    assert_eq!(s.ada.session.remote(&here(&s)), Ok(None), "its own relay");
    assert!(s.ada.session.remote(&here(&other)).unwrap_err().contains("no longer pinned"));
    let info = s.ada.session.account_info(&here(&other));
    assert!(info.remote.is_none() && info.unpinned.is_some());
}
