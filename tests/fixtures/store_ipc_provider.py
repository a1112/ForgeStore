#!/usr/bin/env python3
"""Synthetic CompatForge executor for the store IPC integration test."""

import hashlib
import json
from pathlib import Path
import sys
import time


root = Path(__file__).resolve().parents[1]
provider = root / "provider"
report = json.loads((provider / "report.json").read_bytes())
definition = json.loads((provider / "definition.json").read_bytes())
state_path = provider / "jobs.json"


def save_jobs(jobs):
    pending = state_path.with_suffix(".pending")
    pending.write_text(json.dumps(jobs), encoding="utf-8")
    pending.replace(state_path)


def run(operation, payload):
    jobs = json.loads(state_path.read_bytes())
    app_id = definition["id"]
    if operation == "applications.list":
        if not any(job["status"] == "succeeded" for job in jobs):
            return []
        return [{"application": definition, "installed": True, "generations": {
            "applicationId": app_id, "selectedGeneration": "fixture-generation",
            "generations": [{"id": "fixture-generation", "status": "ready", "definition": definition}],
        }}]
    if operation == "applications.get":
        assert payload == {"id": app_id}
        return {"application": definition}
    if operation == "jobs.submit":
        assert payload["applicationId"] == app_id and payload["kind"] == "install"
        staged = Path(payload["executablePath"])
        assert staged.is_relative_to(root / "cache/windows")
        assert staged.name == definition["installer"]["fileName"]
        assert hashlib.sha256(staged.read_bytes()).hexdigest() == definition["installer"]["sha256"]
        job = {"schemaVersion": "1", "id": f"fixture-job-{len(jobs) + 1}",
               "applicationId": app_id, "status": "running"}
        jobs.append(job)
        save_jobs(jobs)
        return job

    job = next(job for job in jobs if job["id"] == payload["id"])
    if operation == "jobs.cancel":
        assert job["status"] == "running"
        job["status"] = "cancelled"
        save_jobs(jobs)
        return job
    if operation == "jobs.poll":
        if job["id"] == "fixture-job-2" and job["status"] == "running":
            job["status"] = "succeeded"
            save_jobs(jobs)
        elif job["status"] == "running":
            time.sleep(0.1)
        return {"job": job}
    raise ValueError(f"unexpected fixture operation {operation}")


if sys.argv[1:] == ["provider-info"]:
    print(json.dumps(report))
else:
    assert len(sys.argv) == 3 and sys.argv[1] == "service-call"
    bound = json.loads(Path(sys.argv[2]).read_bytes())
    assert bound["schemaVersion"] == "2"
    assert bound["requiredProvider"]["sourceCommit"] == report["sourceCommit"]
    call = bound["request"]
    result = run(call["operation"], call["payload"])
    print(json.dumps({"schemaVersion": "2", "requestId": call["requestId"], "operation": call["operation"],
                      "executor": report, "daemon": {"schemaVersion": "2", "instanceId": "ipc-fixture-daemon",
                                                      "provider": report}, "result": result}))
