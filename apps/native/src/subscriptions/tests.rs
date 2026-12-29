use std::sync::Arc;

use anlg_llm_client::SignIn as _;

use super::{testing::serve_sign_in, *};
use crate::{
    providers::{Vault, testing::FakeVault},
    store::Keys,
};

fn web(address: &str) -> Web {
    Web {
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        instead: Some(address.to_owned()),
    }
}

fn header<'a>(access: &'a anlg_llm_client::Access, name: &str) -> Option<&'a str> {
    let found = access.headers.iter().find(|(known, _)| *known == name);
    found.map(|(_, value)| &**value)
}

#[tokio::test]
async fn each_plan_signs_in_in_its_own_way() {
    let server = serve_sign_in().unwrap();
    let web = web(&server.address);
    for plan in [Plan::Claude, Plan::ChatGpt] {
        let Session::Code(session) = start(plan, &web).await.unwrap() else {
            panic!("{plan:?} gives a code");
        };
        assert!(session.address.contains(&session.state));
        // Nothing is asked with a code that is not of this sign-in.
        let before = server.asked().len();
        let other = finish(plan, &session, "code#other", &web).await;
        assert_eq!(
            other.unwrap_err(),
            "This sign-in expired. Try connecting again."
        );
        assert_eq!(server.asked().len(), before);
        let wrong = finish(plan, &session, "wrong", &web).await;
        assert_eq!(wrong.unwrap_err(), "Not that code.");
        let code = format!("code#{}", session.state);
        let credential = finish(plan, &session, &code, &web).await.unwrap();
        assert!(credential.is_fresh() && credential.refresh.starts_with("refresh-"));
    }
    for (plan, access) in [(Plan::Copilot, "copilot"), (Plan::Grok, "access-")] {
        let Session::Device(session) = start(plan, &web).await.unwrap() else {
            panic!("{plan:?} takes a code");
        };
        assert_eq!(session.code, "ABCD-1234");
        assert_eq!(poll(plan, &session, &web).await.unwrap(), None);
        let credential = poll(plan, &session, &web).await.unwrap().unwrap();
        assert!(credential.access.starts_with(access) && credential.is_fresh());
    }
}

#[tokio::test]
async fn a_sign_in_is_renewed_once_and_kept() {
    let server = serve_sign_in().unwrap();
    let vault = FakeVault::default();
    let keys: Keys = {
        let vault = vault.clone();
        Arc::new(move |name| Vault::read(&vault, name))
    };
    let old = Credential {
        refresh: "old".into(),
        access: "stale".into(),
        expires: 1,
        account_id: Some("account".into()),
    };
    Vault::write(&vault, "llm:chatgpt", &old.write()).unwrap();
    let account = || {
        let account = Account::new(
            Plan::ChatGpt,
            old.clone(),
            keys.clone(),
            web(&server.address),
        );
        account.kept_in(Arc::new(vault.clone()))
    };
    let (one, other) = (account(), account());
    let (one, other) = tokio::join!(one.access(), other.access());
    let (one, other) = (one.unwrap(), other.unwrap());
    assert_eq!(server.asked().len(), 1);
    assert!(server.asked()[0].1.contains("refresh_token=old"));
    assert_eq!((&*one.token, &*other.token), ("access-1", "access-1"));
    assert_eq!(header(&one, "chatgpt-account-id"), Some("account"));
    assert_eq!(header(&one, "originator"), Some("codex_cli_rs"));
    let kept = Credential::read(&vault.keys()["llm:chatgpt"]).unwrap();
    assert_eq!((&*kept.refresh, &*kept.access), ("refresh-1", "access-1"));
    assert_eq!(kept.account_id.as_deref(), Some("account"));

    // What the server says when it no longer takes it.
    let refused = Credential {
        refresh: "wrong".into(),
        ..old.clone()
    };
    let account = Account::new(Plan::Claude, refused, keys, web(&server.address));
    let why = account.access().await.err().unwrap();
    assert_eq!(why, "Not that code.");
}
