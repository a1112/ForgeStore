use forge_store_core::queue::{Action, Backend, JobQueue, JobState, QueueError, WorkerOutcome};
use std::{sync::Barrier, thread};

#[test]
fn queue_persists_and_serializes_per_application() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("jobs.sqlite3");
    let queue = JobQueue::open(&db).unwrap();
    let first = queue
        .enqueue("7zip", Backend::Compatforge, Action::Install)
        .unwrap();
    assert!(queue
        .enqueue("7zip", Backend::Compatforge, Action::Update)
        .is_err());
    let second = queue
        .enqueue("firefox", Backend::Flatpak, Action::Install)
        .unwrap();
    assert_eq!(queue.start_next().unwrap().unwrap().id, first.id);
    assert_eq!(queue.start_next().unwrap().unwrap().id, second.id);
    queue.finish(&first.id, true, Some("generation-1")).unwrap();
    drop(queue);
    let queue = JobQueue::open(&db).unwrap();
    assert_eq!(
        queue.get(&first.id).unwrap().unwrap().state,
        JobState::Succeeded
    );
    assert_eq!(
        queue.get(&second.id).unwrap().unwrap().state,
        JobState::Interrupted
    );
    queue
        .enqueue("firefox", Backend::Flatpak, Action::Update)
        .unwrap();
}

#[test]
fn queued_cancellation_prevents_execution() {
    let dir = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&dir.path().join("jobs.sqlite3")).unwrap();
    let job = queue
        .enqueue("7zip", Backend::Compatforge, Action::Install)
        .unwrap();
    queue.cancel(&job.id).unwrap();
    assert_eq!(
        queue.get(&job.id).unwrap().unwrap().state,
        JobState::Cancelled
    );
    assert!(queue.start_next().unwrap().is_none());
}

#[test]
fn running_cancellation_requires_worker_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&dir.path().join("jobs.sqlite3")).unwrap();
    let job = queue
        .enqueue("7zip", Backend::Compatforge, Action::Install)
        .unwrap();
    queue.start_next().unwrap();
    queue.cancel(&job.id).unwrap();
    assert_eq!(
        queue.get(&job.id).unwrap().unwrap().state,
        JobState::Cancelling
    );
    assert!(queue.finish(&job.id, true, Some("false-success")).is_err());
    queue.acknowledge_cancel(&job.id).unwrap();
    assert_eq!(
        queue.get(&job.id).unwrap().unwrap().state,
        JobState::Cancelled
    );
}

#[test]
fn failed_job_can_be_retried_without_reusing_identity() {
    let dir = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&dir.path().join("jobs.sqlite3")).unwrap();
    let job = queue
        .enqueue("7zip", Backend::Compatforge, Action::Install)
        .unwrap();
    queue.start_next().unwrap();
    queue
        .finish(&job.id, false, Some("installer rejected"))
        .unwrap();
    let retry = queue.retry(&job.id).unwrap();
    assert_ne!(job.id, retry.id);
    assert_eq!(retry.state, JobState::Queued);
}

#[test]
fn provider_success_after_cancel_request_is_reported_as_success() {
    let dir = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&dir.path().join("jobs.sqlite3")).unwrap();
    let job = queue
        .enqueue("7zip", Backend::Compatforge, Action::Install)
        .unwrap();
    queue.start_next().unwrap();
    queue.cancel(&job.id).unwrap();
    queue
        .record_worker_outcome(&job.id, WorkerOutcome::Completed)
        .unwrap();
    let job = queue.get(&job.id).unwrap().unwrap();
    assert_eq!(job.state, JobState::Succeeded);
    assert_eq!(
        job.detail.as_deref(),
        Some("provider completed before cancellation")
    );
}

#[test]
fn provider_cancellation_without_a_request_is_a_failure() {
    let directory = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&directory.path().join("jobs.sqlite")).unwrap();
    let job = queue
        .enqueue("7zip", Backend::Compatforge, Action::Install)
        .unwrap();
    assert!(queue
        .record_worker_outcome(&job.id, WorkerOutcome::Cancelled)
        .is_err());
    queue.start_next().unwrap();
    queue
        .record_worker_outcome(&job.id, WorkerOutcome::Cancelled)
        .unwrap();
    let job = queue.get(&job.id).unwrap().unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(
        job.detail.as_deref(),
        Some("backend cancelled without a store cancellation request")
    );
    assert!(matches!(
        queue.cancel(&job.id),
        Err(QueueError::InvalidTransition)
    ));
    assert!(queue
        .record_worker_outcome(&job.id, WorkerOutcome::Completed)
        .is_err());
    assert_eq!(queue.get(&job.id).unwrap(), Some(job));
}

#[test]
fn package_cancellation_is_only_accepted_before_the_job_starts() {
    let directory = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&directory.path().join("jobs.sqlite")).unwrap();
    let queued = queue
        .enqueue(
            "org.forgeos.example",
            Backend::ForgePackage,
            Action::Install,
        )
        .unwrap();
    queue.cancel(&queued.id).unwrap();
    assert_eq!(
        queue.get(&queued.id).unwrap().unwrap().state,
        JobState::Cancelled
    );

    let running = queue.retry(&queued.id).unwrap();
    assert_eq!(queue.start_next().unwrap().unwrap().id, running.id);
    assert!(matches!(
        queue.cancel(&running.id),
        Err(QueueError::PackageTransactionRunning)
    ));
    assert_eq!(
        queue.get(&running.id).unwrap().unwrap().state,
        JobState::Running
    );
    queue
        .record_worker_outcome(&running.id, WorkerOutcome::Completed)
        .unwrap();
    assert!(matches!(
        queue.cancel(&running.id),
        Err(QueueError::InvalidTransition)
    ));
    assert!(matches!(
        queue.cancel("missing"),
        Err(QueueError::JobNotFound)
    ));
}

#[test]
fn concurrent_cancel_and_completion_reach_a_terminal_state() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("jobs.sqlite");
    let worker = JobQueue::open(&path).unwrap();
    let client = JobQueue::open(&path).unwrap();
    for index in 0..24 {
        let job = worker
            .enqueue("7zip", Backend::Compatforge, Action::Install)
            .unwrap();
        worker.start_next().unwrap();
        let competing_requests = Barrier::new(2);
        let outcome = match index % 3 {
            0 => WorkerOutcome::Completed,
            1 => WorkerOutcome::Failed("provider failed"),
            _ => WorkerOutcome::Cancelled,
        };
        let cancel = thread::scope(|scope| {
            let cancellation = scope.spawn(|| {
                competing_requests.wait();
                client.cancel(&job.id)
            });
            competing_requests.wait();
            worker.record_worker_outcome(&job.id, outcome).unwrap();
            cancellation.join().unwrap()
        });
        assert!(
            matches!(cancel, Ok(()) | Err(QueueError::InvalidTransition)),
            "{cancel:?}"
        );
        let settled = worker.get(&job.id).unwrap().unwrap();
        let expected = match (index % 3, cancel.is_ok()) {
            (0, false) => (JobState::Succeeded, None),
            (0, true) => (
                JobState::Succeeded,
                Some("provider completed before cancellation"),
            ),
            (1, _) => (JobState::Failed, Some("provider failed")),
            (_, true) => (JobState::Cancelled, None),
            (_, false) => (
                JobState::Failed,
                Some("backend cancelled without a store cancellation request"),
            ),
        };
        assert_eq!((settled.state, settled.detail.as_deref()), expected);
    }
}

#[test]
fn restart_preserves_confirmed_results_and_marks_unconfirmed_jobs_interrupted() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("jobs.sqlite");
    let queue = JobQueue::open(&path).unwrap();
    let start = |app_id| {
        let job = queue
            .enqueue(app_id, Backend::Compatforge, Action::Install)
            .unwrap();
        assert_eq!(queue.start_next().unwrap().unwrap().id, job.id);
        job
    };
    let confirmed = [
        ("completed", WorkerOutcome::Completed, JobState::Succeeded),
        (
            "failed",
            WorkerOutcome::Failed("provider failed"),
            JobState::Failed,
        ),
        ("cancelled", WorkerOutcome::Cancelled, JobState::Cancelled),
    ]
    .map(|(app, outcome, state)| {
        let job = start(app);
        queue.cancel(&job.id).unwrap();
        queue.record_worker_outcome(&job.id, outcome).unwrap();
        let settled = queue.get(&job.id).unwrap().unwrap();
        assert_eq!(settled.state, state);
        settled
    });
    let running = start("unconfirmed-running");
    let cancelling = start("unconfirmed-cancelling");
    queue.cancel(&cancelling.id).unwrap();
    let queued = queue
        .enqueue("queued", Backend::Compatforge, Action::Install)
        .unwrap();
    drop(queue);

    let queue = JobQueue::open(&path).unwrap();
    for settled in confirmed {
        assert_eq!(queue.get(&settled.id).unwrap().as_ref(), Some(&settled));
    }
    for unconfirmed in [running, cancelling] {
        let recovered = queue.get(&unconfirmed.id).unwrap().unwrap();
        assert_eq!(recovered.state, JobState::Interrupted);
        assert_eq!(
            recovered.detail.as_deref(),
            Some("worker stopped before confirmation")
        );
        assert!(queue
            .record_worker_outcome(&recovered.id, WorkerOutcome::Completed)
            .is_err());
        let retry = queue.retry(&recovered.id).unwrap();
        assert_ne!(retry.id, recovered.id);
        assert_eq!(retry.state, JobState::Queued);
        assert_eq!(queue.get(&recovered.id).unwrap(), Some(recovered));
    }
    assert_eq!(queue.get(&queued.id).unwrap().as_ref(), Some(&queued));
    assert_eq!(queue.start_next().unwrap().unwrap().id, queued.id);
}

#[test]
fn recent_jobs_are_bounded_and_report_older_history() {
    let dir = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&dir.path().join("jobs.sqlite3")).unwrap();
    for index in 0..70 {
        let job = queue
            .enqueue(&format!("app{index}"), Backend::Flatpak, Action::Install)
            .unwrap();
        queue.start_next().unwrap();
        queue.finish(&job.id, true, None).unwrap();
    }
    let (recent, has_more) = queue.list_recent(64).unwrap();
    assert_eq!(recent.len(), 64);
    assert!(has_more);
    assert_eq!(recent.first().unwrap().app_id, "app6");
    assert_eq!(recent.last().unwrap().app_id, "app69");
}

#[test]
fn active_jobs_keep_their_places_ahead_of_the_history_cutoff() {
    let directory = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&directory.path().join("jobs.sqlite")).unwrap();
    let running = queue
        .enqueue("running", Backend::Compatforge, Action::Install)
        .unwrap();
    let cancelling = queue
        .enqueue("cancelling", Backend::Compatforge, Action::Install)
        .unwrap();
    queue.start_next().unwrap();
    queue.start_next().unwrap();
    queue.cancel(&cancelling.id).unwrap();
    for index in 0..64 {
        let job = queue
            .enqueue(
                &format!("history-{index}"),
                Backend::Flatpak,
                Action::Install,
            )
            .unwrap();
        queue.start_next().unwrap();
        queue.finish(&job.id, true, None).unwrap();
    }
    let pending = queue
        .enqueue("pending", Backend::Compatforge, Action::Install)
        .unwrap();

    let (visible, more_history) = queue.list_recent(64).unwrap();
    assert_eq!(visible.len(), 64);
    assert!(more_history);
    assert_eq!(visible[0].id, running.id);
    assert_eq!(visible[0].state, JobState::Running);
    assert_eq!(visible[1].id, cancelling.id);
    assert_eq!(visible[1].state, JobState::Cancelling);
    assert_eq!(visible[2].app_id, "history-3");
    assert_eq!(visible[62].app_id, "history-63");
    assert_eq!(visible[63], pending);
}

#[test]
fn active_jobs_can_exceed_the_history_window() {
    let directory = tempfile::tempdir().unwrap();
    let queue = JobQueue::open(&directory.path().join("jobs.sqlite")).unwrap();
    let jobs = (0..65)
        .map(|index| {
            queue
                .enqueue(
                    &format!("pending-{index}"),
                    Backend::Flatpak,
                    Action::Install,
                )
                .unwrap()
        })
        .collect::<Vec<_>>();

    let (visible, more_history) = queue.list_recent(64).unwrap();
    assert_eq!(visible, jobs);
    assert!(!more_history);

    queue.cancel(&jobs[1].id).unwrap();
    let (visible, more_history) = queue.list_recent(64).unwrap();
    let remaining = jobs
        .iter()
        .filter(|job| job.id != jobs[1].id)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(visible, remaining);
    assert!(more_history);
}
