use forge_store_core::queue::Action;
use forge_store_core::service_api::{
    decode_reply, encode_reply, parse_request, ApiError, ErrorCode, JobReceipt, ServiceError,
    StoreRequest, StoreSnapshot,
};
use serde_json::{json, Value};

#[test]
fn store_ipc_rejects_unknown_fields_and_oversize() {
    let valid = b"{\"schemaVersion\":1,\"requestId\":\"ui-1\",\"operation\":\"enqueue\",\"payload\":{\"appId\":\"7zip\",\"action\":\"install\"}}\n";
    let parsed = parse_request(valid).unwrap();
    assert!(matches!(parsed, StoreRequest::Enqueue { .. }));
    assert!(parse_request(b"{\"schemaVersion\":1,\"requestId\":\"ui-1\",\"operation\":\"snapshot\",\"payload\":{},\"extra\":true}\n").is_err());
    assert!(parse_request(&vec![b'x'; 4097]).is_err());
    assert!(parse_request(b"{\"schemaVersion\":1,\"requestId\":\"ui-1\",\"operation\":\"enqueue\",\"payload\":{\"appId\":\"evil;rm\",\"action\":\"install\"}}\n").is_err());
    assert!(parse_request(
        b"{\"schemaVersion\":1,\"requestId\":\"ui-1\",\"operation\":\"snapshot\",\"payload\":{}}\n"
    )
    .is_ok());
}

#[test]
fn typed_requests_keep_the_v1_wire_shape() {
    let request_id = "legacy-ui".to_owned();
    let cases = [
        (
            StoreRequest::Snapshot {
                request_id: request_id.clone(),
            },
            "snapshot",
            json!({}),
        ),
        (
            StoreRequest::Enqueue {
                request_id: request_id.clone(),
                app_id: "fixture".into(),
                action: Action::Install,
            },
            "enqueue",
            json!({"appId":"fixture","action":"install"}),
        ),
        (
            StoreRequest::Cancel {
                request_id: request_id.clone(),
                job_id: "job-1".into(),
            },
            "cancel",
            json!({"jobId":"job-1"}),
        ),
        (
            StoreRequest::Retry {
                request_id: request_id.clone(),
                job_id: "job-1".into(),
            },
            "retry",
            json!({"jobId":"job-1"}),
        ),
    ];
    for (request, operation, payload) in cases {
        let wire = request.encode().unwrap();
        assert_eq!(wire.last(), Some(&b'\n'));
        assert_eq!(
            serde_json::from_slice::<Value>(&wire).unwrap(),
            json!({
                "schemaVersion":1,"requestId":request_id,"operation":operation,"payload":payload,
            })
        );
        assert_eq!(parse_request(&wire).unwrap(), request);
    }
}

#[test]
fn unknown_versions_and_ambiguous_frames_are_rejected() {
    let newer = b"{\"schemaVersion\":9,\"requestId\":\"ctl-9\",\"operation\":\"next-version-call\",\"payload\":{}}\n";
    assert!(
        matches!(parse_request(newer), Err(ApiError::UnsupportedVersion { request_id, received: 9 }) if request_id == "ctl-9")
    );
    let invalid = [
        r#"{"schemaVersion":1,"schemaVersion":9,"requestId":"a","operation":"snapshot","payload":{}}"#,
        r#"{"schemaVersion":1,"requestId":"a","operation":"retry","payload":{"jobId":"one","jobId":"two"}}"#,
        r#"{"schemaVersion":1,"requestId":"a","operation":"enqueue","payload":["app","install"]}"#,
        r#"{"schemaVersion":1,"requestId":"a","operation":"snapshot","payload":[]}"#,
        r#"{"schemaVersion":1,"requestId":"a","operation":"snapshot","payload":{"scope":"any"}}"#,
        r#"[1,"a","snapshot",{}]"#,
    ];
    for line in invalid {
        assert!(
            parse_request(format!("{line}\n").as_bytes()).is_err(),
            "{line}"
        );
    }
}

#[test]
fn typed_reply_validates_correlation_and_result_shape() {
    let receipt = JobReceipt {
        job_id: "job-1".into(),
    };
    let wire = encode_reply("ctl-1", Ok(&receipt)).unwrap();
    assert_eq!(
        decode_reply::<JobReceipt>(&wire, "ctl-1").unwrap().unwrap(),
        receipt
    );
    assert!(matches!(
        decode_reply::<JobReceipt>(&wire, "another"),
        Err(ApiError::ReplyMismatch)
    ));
    assert!(decode_reply::<StoreSnapshot>(&wire, "ctl-1").is_err());

    let error = ServiceError::new(ErrorCode::Conflict, "job is still active");
    let wire = encode_reply::<JobReceipt>("ctl-1", Err(error)).unwrap();
    let refusal = decode_reply::<JobReceipt>(&wire, "ctl-1")
        .unwrap()
        .unwrap_err();
    assert_eq!(refusal.code, ErrorCode::Conflict);
    for line in [
        r#"{"schemaVersion":1,"requestId":"ctl-1","ok":true,"result":["job-1"]}"#,
        r#"{"schemaVersion":1,"requestId":"ctl-1","ok":true,"result":{"jobId":7}}"#,
        r#"{"schemaVersion":1,"requestId":"ctl-1","ok":false,"result":{"jobId":"job-1"},"error":{"code":"conflict","message":"busy"}}"#,
        r#"{"schemaVersion":2,"requestId":"ctl-1","ok":true,"result":{"jobId":"job-1"}}"#,
    ] {
        assert!(decode_reply::<JobReceipt>(format!("{line}\n").as_bytes(), "ctl-1").is_err());
    }
}
