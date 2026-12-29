//! The automations, with one that ran and what was learned from the meetings.

use std::path::Path;

use anlg_automation_runtime::{AutomationRunRecord, AutomationRunStatus};
use gpui::{HeadlessAppContext, WindowHandle};
use librelog_native::{
    store::{Action, Period, Step, Store, Trigger, Workflow, change_workflows, set_settings},
    ui::theme::Appearance,
    views::Shell,
};
use serde_json::json;

use super::{capture, click, scroll, settle};

pub fn pages(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let name = format!("{name}-{}.png", appearance.name());
        capture(cx, window, &out.join(name));
    };
    let store = cx.update(|cx| cx.global::<Store>().clone());
    store
        .block_on(|db| async move {
            let export = Workflow {
                enabled: true,
                steps: vec![Step::new(Action::MarkdownExport {
                    directory: "/home/ana/Notas".into(),
                    options: None,
                })],
                last_run: Some(AutomationRunRecord {
                    at: (chrono::Utc::now() - chrono::Duration::hours(3)).to_rfc3339(),
                    status: AutomationRunStatus::Success,
                    detail: "/home/ana/Notas/2026-12-20 Lançamento.md".into(),
                }),
                ..Workflow::new("Exportar o resumo")
            };
            let weekly = Workflow {
                trigger: Trigger::Schedule,
                steps: vec![
                    Step::new(Action::MeetingDigest {
                        period: Period::Week,
                        folder_path: "Trabalho".into(),
                    }),
                    Step::new(Action::MoveToFolder {
                        folder_path: String::new(),
                    }),
                ],
                ..Workflow::new("Resumo da semana")
            };
            change_workflows(&db, |list| *list = vec![weekly, export]).await?;
            let topics = json!([{
                "title": "Lançamento", "updatedAt": "2026-12-20T12:00:00.000Z",
                "facts": [
                    { "text": "O lançamento passou para 15 de janeiro.", "sessionId": "s1",
                      "meetingTitle": "Reunião de produto", "check": "found", "quoteMs": 1000,
                      "quote": "o lançamento passa para o dia quinze" },
                    { "text": "O texto final custa mil reais.", "sessionId": "s1",
                      "meetingTitle": "Reunião de produto", "check": "not_found" },
                ],
            }]);
            let profile = "## Prioridades\n- O lançamento de janeiro.\n\n## Pessoas\n- Ana, que aprova o texto final.";
            set_settings(
                &db,
                [
                    ("agent_profile_doc".into(), profile.into()),
                    (
                        "agent_profile_updated_at".into(),
                        "2026-12-20T12:00:00.000Z".into(),
                    ),
                    ("knowledge_base_enabled".into(), true.into()),
                    ("knowledge_base_topics".into(), topics.to_string().into()),
                    (
                        "automation_markdown_mirror_directory".into(),
                        "/home/ana/Cofre".into(),
                    ),
                ],
            )
            .await
        })
        .unwrap();
    settle(cx);
    click(cx, window, 80., 527.);
    picture(cx, "automations");
    scroll(cx, window, 600., 500., -2000.);
    picture(cx, "automations-below");
    click(cx, window, 340., 181.);
    picture(cx, "automations-mirror");
    click(cx, window, 340., 245.);
    picture(cx, "automations-schedule");
    scroll(cx, window, 600., 500., -400.);
    picture(cx, "automations-schedule-below");
    click(cx, window, 340., 295.);
    picture(cx, "automations-export");
}
