use super::*;
use serde_json::json;
use std::io::Write;

#[test]
fn codex_commits_complete_lines_and_preserves_tool_order() {
    let path = std::env::temp_dir().join(format!("stoat-log-test-{}.jsonl", std::process::id()));
    let mut file = File::create_new(&path).unwrap();
    let mut cursor = Cursor {
        path: path.clone(),
        agent: "codex".into(),
        thread: Some("thread".into()),
        ..Default::default()
    };
    for event in [
        json!({"type":"session_meta","payload":{"id":"thread"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":"not a displayed event"}}),
        json!({"type":"event_msg","payload":{"type":"user_message","message":"test"}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"shell","call_id":"a","arguments":"{\"cmd\":\"pwd\"}"}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a","output":"directory"}}),
    ] {
        writeln!(file, "{event}").unwrap();
    }
    write!(
        file,
        "{}",
        json!({"type":"event_msg","payload":{"type":"agent_message","message":"done"}})
    )
    .unwrap();
    assert!(cursor.read_updates().unwrap());
    assert_eq!(
        cursor.log.entries,
        [
            Entry::User("test".into()),
            Entry::Tool {
                command: "pwd".into(),
                output: "directory".into()
            }
        ]
    );
    assert!(!cursor.read_updates().unwrap());
    writeln!(file).unwrap();
    assert!(cursor.read_updates().unwrap());
    assert_eq!(
        cursor.log.entries.last(),
        Some(&Entry::Reply("done".into()))
    );
    file.set_len(0).unwrap();
    assert!(cursor.read_updates().unwrap());
    assert!(cursor.log.entries.is_empty());
    drop(file);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn claude_tool_result_is_not_a_user_prompt() {
    let mut log = Log::default();
    log.message(&json!({"role":"assistant","content":[{"type":"tool_use","id":"a","name":"Edit","input":{"file_path":"test","old_string":"a","new_string":"b"}}]}));
    log.message(
        &json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"a","content":"ok"}]}),
    );
    assert_eq!(
        log.entries,
        [
            Entry::Tool {
                command: "Edit".into(),
                output: "ok".into()
            },
            Entry::File {
                path: "test".into(),
                diff: "-a\n+b".into()
            }
        ]
    );
}

#[test]
fn pi_retains_active_ancestry_on_fork() {
    let mut cursor = Cursor::default();
    for (id, parent, role, text) in [
        ("root", None, "user", "ask"),
        ("old", Some("root"), "assistant", "old"),
        ("new", Some("root"), "assistant", "new"),
    ] {
        cursor.pi(&json!({"type":"message","id":id,"parentId":parent,"message":{"role":role,"content":text}}));
    }
    assert_eq!(
        cursor.log.entries,
        [Entry::User("ask".into()), Entry::Reply("new".into())]
    );
}

#[test]
fn reused_addresses_clear_stale_transcripts() {
    let mut reader = Transcripts::default();
    reader.cursors.insert(
        "t1".into(),
        Cursor {
            created: 1,
            ..Default::default()
        },
    );
    let t = Terminal {
        address: "t1".into(),
        created_ms: 2,
        agent: Some("pi".into()),
        labels: [
            ("stoat".to_owned(), "1".to_owned()),
            ("stoat-log".to_owned(), "new".to_owned()),
        ]
        .into(),
        ..Default::default()
    };
    let mut notices = Vec::new();
    reader.update(
        &Snapshot {
            terminals: vec![t],
            ..Default::default()
        },
        |address, entries, _| notices.push((address, entries)),
    );
    assert_eq!(notices, vec![("t1".into(), vec![])]);
    assert!(reader.cursors.is_empty());
}

#[test]
fn current_codex_items_keep_original_text() {
    let mut log = Log::default();
    for (kind, block, text) in [
        ("UserMessage", "text", "原样  两个空格"),
        ("AgentMessage", "Text", "reply"),
    ] {
        assert!(log.codex(&json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":kind,"content":[{"type":block,"text":text}]}}})));
    }
    assert_eq!(
        log.entries,
        [
            Entry::User("原样  两个空格".into()),
            Entry::Reply("reply".into())
        ]
    );
}

#[test]
fn pending_patches_count_towards_history_budget() {
    let mut cursor = Cursor::default();
    for i in 0..4 {
        let id = i.to_string();
        cursor.log.start(&id, "apply_patch".into());
        cursor.log.patches.insert(id, "a".repeat(MAX_HISTORY / 3));
    }
    cursor.compact();
    assert!(cursor.log.patches.len() <= 3);
    assert_eq!(cursor.log.patches.len(), cursor.log.pending.len());
}

fn completed(item: Value) -> Value {
    json!({"type":"event_msg", "payload":{"type":"item_completed", "item":item}})
}

#[test]
fn codex_summaries_exclude_raw_content_and_compatibility_duplicates() {
    let mut log = Log::default();
    for record in [
        completed(json!({"type":"Reasoning","id":"a","summary_text":[],"raw_content":["private"]})),
        json!({"type":"event_msg","payload":{"type":"agent_reasoning_raw_content","text":"private"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"text","text":"private"}]}}),
        completed(
            json!({"type":"Reasoning","id":"b","summary_text":["检查目录","核对变更"],"raw_content":["private"]}),
        ),
        json!({"type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"检查目录"},{"type":"summary_text","text":"核对变更"}],"content":[{"type":"reasoning_text","text":"private"}],"encrypted_content":"secret"}}),
        json!({"type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"下一步"}]}}),
    ] {
        log.codex(&record);
    }
    assert_eq!(
        log.entries,
        [
            Entry::Thinking("检查目录\n\n核对变更".into()),
            Entry::Thinking("下一步".into()),
        ]
    );
}

#[test]
fn codex_repeated_turns_and_markdown_are_preserved_verbatim() {
    let mut log = Log::default();
    let markdown = "# 标题\n\n|文件|状态|\n|---|---|\n|[结果](https://example.com)|好|\n\n```rust\nfn main() {}\n```";
    for turn in 1..=2 {
        let message = completed(
            json!({"type":"UserMessage","id":format!("u-{turn}"),"content":[{"type":"text","text":"继续"}]}),
        );
        assert!(log.codex(&message));
        assert!(!log.codex(&message));
        assert!(!log.codex(
            &json!({"type":"event_msg","payload":{"type":"user_message","message":"继续"}})
        ));
        assert!(log.codex(&completed(json!({"type":"AgentMessage","id":format!("a-{turn}"),"content":[{"type":"Text","text":markdown}]}))));
        assert!(!log.codex(
            &json!({"type":"event_msg","payload":{"type":"agent_message","message":markdown}})
        ));
    }
    assert_eq!(log.entries.len(), 4);
    for turn in log.entries.chunks_exact(2) {
        assert_eq!(
            turn,
            [Entry::User("继续".into()), Entry::Reply(markdown.into())]
        );
    }
}

#[test]
fn codex_nested_commands_and_mcp_keep_structured_outputs() {
    let mut log = Log::default();
    for record in [
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"wrapper","input":"opaque"}}),
        completed(
            json!({"type":"CommandExecution","id":"nested","command":["/bin/zsh","-lc","ls"],"aggregated_output":"a.md\n","status":"completed"}),
        ),
        json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"wrapper","output":"duplicate"}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"c","arguments":"{\"cmd\":\"pwd\"}"}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"read","call_id":"m","arguments":"{}"}}),
        completed(
            json!({"type":"McpToolCall","id":"m","server":"files","tool":"read","result":{"content":[{"type":"text","text":"ok"},{"type":"image","data":"opaque"}]}}),
        ),
        completed(
            json!({"type":"CommandExecution","id":"c","command":["pwd"],"aggregated_output":"/tmp"}),
        ),
        json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":"duplicate"}}),
    ] {
        log.codex(&record);
    }
    assert_eq!(
        log.entries,
        [
            Entry::Tool {
                command: "ls".into(),
                output: "a.md\n".into()
            },
            Entry::Tool {
                command: "pwd".into(),
                output: "/tmp".into()
            },
            Entry::Tool {
                command: "files · read".into(),
                output: "ok".into()
            },
        ]
    );
}

#[test]
fn codex_file_change_only_displays_applied_edits_once() {
    let mut log = Log::default();
    let diff = "@@ -1 +1 @@\n-old\n+new\n";
    let patch =
        json!({"a.rs":{"type":"add","content":"abc"},"b.rs":{"type":"update","unified_diff":diff}});
    for record in [
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":"f","input":"*** Add File: a.rs\n+abc\n*** End Patch"}}),
        completed(
            json!({"type":"FileChange","id":"f","changes":patch,"status":"completed","stdout":"ok","stderr":""}),
        ),
        json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"f","output":"Success."}}),
        completed(
            json!({"type":"FileChange","id":"failed","changes":patch,"status":"failed","stdout":"","stderr":"denied"}),
        ),
    ] {
        log.codex(&record);
    }
    assert_eq!(
        log.entries,
        [
            Entry::Tool {
                command: "apply_patch".into(),
                output: "ok".into()
            },
            Entry::File {
                path: "a.rs".into(),
                diff: "abc".into()
            },
            Entry::File {
                path: "b.rs".into(),
                diff: diff.into()
            },
            Entry::Tool {
                command: "apply_patch".into(),
                output: "denied".into()
            },
        ]
    );
}

#[test]
fn claude_public_thinking_and_replayed_messages() {
    let mut log = Log::default();
    let message = json!({"uuid":"id","type":"assistant","thinkingDisplay":"summarized","message":{"role":"assistant","content":[
        {"type":"thinking","thinking":"查找用例","signature":"private"},
        {"type":"redacted_thinking","data":"private"},
        {"type":"text","text":"已找到"}
    ]}});
    assert!(log.claude(&message));
    assert!(!log.claude(&message));
    assert!(!log.claude(&json!({"uuid":"hidden","thinkingDisplay":"omitted","message":{"role":"assistant","content":[{"type":"thinking","thinking":"private"}]}})));
    assert!(
        !log.message(
            &json!({"role":"system","content":[{"type":"thinking","thinking":"private"}]})
        )
    );
    assert_eq!(
        log.entries,
        [
            Entry::Thinking("查找用例".into()),
            Entry::Reply("已找到".into())
        ]
    );
}

#[test]
fn only_matching_local_launches_may_resolve_histories() {
    let id = "12345678-1234-4234-9234-123456789abc";
    let mut t = Terminal {
        cwd: "/test".into(),
        address: "t1".into(),
        agent: Some("claude".into()),
        labels: [("stoat-log".into(), id.into())].into(),
        argv: vec![
            "claude".into(),
            "--model".into(),
            "opus".into(),
            "--resume".into(),
            id.into(),
        ],
        ..Default::default()
    };
    assert!(
        t.transcript_path()
            .unwrap()
            .ends_with(format!("-test/{id}.jsonl"))
    );
    t.argv.pop();
    t.argv.push("00000000-0000-4000-8000-000000000000".into());
    assert!(t.transcript_path().is_none());
    let path = std::env::temp_dir().join(format!("stoat-{id}.jsonl"));
    t.agent = Some("pi".into());
    t.argv = vec![
        "pi".into(),
        "--session".into(),
        path.to_str().unwrap().into(),
    ];
    assert_eq!(t.transcript_path(), Some(path));
    t.address = "remote/t1".into();
    assert!(t.transcript_path().is_none());
}

#[test]
fn pi_multi_edit_results_and_redacted_blocks() {
    let mut cursor = Cursor::default();
    for record in [
        json!({"type":"message","id":"m1","message":{"role":"assistant","content":[
            {"type":"thinking","thinking":"private","redacted":true},
            {"type":"thinking","thinking":"检查编辑结果","thinkingSignature":"private"},
            {"type":"toolCall","id":"a","name":"edit","arguments":{"path":"file","edits":[{"oldText":"a","newText":"b"},{"oldText":"c","newText":"d"}]}},
            {"type":"toolCall","id":"b","name":"write","arguments":{"path":"other","content":"failed"}}
        ]}}),
        json!({"type":"message","id":"m2","parentId":"m1","message":{"role":"toolResult","toolCallId":"b","isError":true,"content":[{"type":"text","text":"denied"}]}}),
        json!({"type":"message","id":"m3","parentId":"m2","message":{"role":"toolResult","toolCallId":"a","isError":false,"content":[{"type":"text","text":"ok"}]}}),
    ] {
        cursor.pi(&record);
    }
    assert_eq!(
        cursor.log.entries,
        [
            Entry::Thinking("检查编辑结果".into()),
            Entry::Tool {
                command: "edit".into(),
                output: "ok".into()
            },
            Entry::Tool {
                command: "write".into(),
                output: "denied".into()
            },
            Entry::File {
                path: "file".into(),
                diff: "-a\n+b\n-c\n+d".into()
            },
        ]
    );
}

#[test]
fn pi_return_to_sibling_restores_its_messages() {
    let mut cursor = Cursor::default();
    for (id, parent) in [
        ("A", None),
        ("B", Some("A")),
        ("C", Some("A")),
        ("D", Some("B")),
    ] {
        cursor.pi(&json!({"type":"message","id":id,"parentId":parent,"message":{"role":"user","content":id}}));
    }
    assert_eq!(
        cursor.log.entries,
        ["A", "B", "D"].map(|s| Entry::User(s.into()))
    );
}

#[test]
fn multilingual_codex_utf8() {
    for &(lang, sample) in crate::visual::languages::SAMPLES {
        let mut log = Log::default();
        for kind in ["user_message", "agent_message"] {
            let record = json!({"type":"event_msg","payload":{"type":kind,"message":sample}});
            let encoded = serde_json::to_vec(&record).unwrap();
            assert!(
                log.codex(&serde_json::from_slice(&encoded).unwrap()),
                "{lang}"
            );
        }
        assert_eq!(
            log.entries,
            [Entry::User(sample.into()), Entry::Reply(sample.into())],
            "{lang}"
        );
    }
}

#[test]
fn codex_activity_follows_the_agent_across_public_events() {
    use crate::conversation::AgentState;
    let mut log = Log::default();
    for (id, kind, model) in [
        ("1", "started", Some("model")),
        ("2", "interacted", None),
        ("3", "completed", None),
    ] {
        assert!(log.codex(
            &json!({"type":"event_msg","payload":{"type":"item_completed",
            "item":{"type":"SubAgentActivity","kind":kind,"id":id,"agent_thread_id":"child",
            "agent_path":"/root/reader","model":model}}})
        ));
    }
    assert!(
        matches!(log.entries.as_slice(),[Entry::Agent{name,state:AgentState::Complete,details,..}]
        if name=="/root/reader"&&details=="model")
    );
    assert!(log.codex(
        &json!({"type":"event_msg","payload":{"type":"item_completed",
        "item":{"type":"ImageView","id":"img","path":"icon.png"}}})
    ));
    assert!(matches!(&log.entries[1],Entry::Image(src) if &**src=="icon.png"));
    assert!(log.codex(&json!({"type":"event_msg","payload":{"type":"item_completed",
        "item":{"type":"UserMessage","id":"user","content":[{"type":"text","text":"look"},{"type":"local_image","path":"photo.jpg"}]}}})));
    assert!(matches!(&log.entries[3],Entry::Image(src) if &**src=="photo.jpg"));
}

#[test]
fn claude_task_and_embedded_image_keep_the_result_and_usage() {
    use crate::conversation::AgentState;
    let mut log = Log::default();
    assert!(log.claude(&json!({"uuid":"1","type":"assistant","message":{"role":"assistant",
        "usage":{"input_tokens":120,"cache_read_input_tokens":50,"output_tokens":5},
        "content":[{"type":"tool_use","id":"a","name":"Agent","input":{"description":"Read docs","subagent_type":"Explore"}}]}})));
    assert!(
        log.claude(&json!({"uuid":"2","type":"user","message":{"role":"user",
        "content":[{"type":"tool_result","tool_use_id":"a","content":"done"},
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AQID"}}]}}))
    );
    assert_eq!(log.usage.unwrap().used, 175);
    assert!(
        matches!(&log.entries[0], Entry::Agent{state:AgentState::Complete,details,..} if details=="Explore\ndone")
    );
    assert!(matches!(&log.entries[1], Entry::Image(src) if &**src=="data:image/png;base64,AQID"));
}

#[test]
fn asynchronous_claude_launch_has_no_internal_output_and_completes_once() {
    use crate::conversation::AgentState;
    let mut log = Log::default();
    assert!(log.claude(&json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"call","name":"Agent","input":{"description":"Check"}}]}})));
    assert!(log.claude(&json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"call","content":"private launcher metadata"}]},"toolUseResult":{"isAsync":true,"agentId":"task","status":"async_launched"}})));
    assert!(
        matches!(log.entries.as_slice(),[Entry::Agent{state:AgentState::Active,details,..}] if !details.contains("private"))
    );
    assert!(log.claude(&json!({"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user","content":"<task-notification><tool-use-id>call</tool-use-id><task-id>task</task-id><status>completed</status><result>17</result></task-notification>"}})));
    assert!(
        matches!(log.entries.as_slice(),[Entry::Agent{state:AgentState::Complete,details,..}] if details=="17")
    );
    let mut child = Log::default();
    assert!(child.claude(&json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"SubagentHandback","id":"result","input":{"message":"17"}}]}})));
    assert_eq!(child.entries, [Entry::Reply("17".into())]);
}
