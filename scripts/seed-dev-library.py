#!/usr/bin/env python3
"""Fill a scratch library (default target/dev-library) with sample recordings
for UI development. Never point this at the real iCloud library."""
import json, os, random, shutil, sys, datetime, uuid

root = sys.argv[1] if len(sys.argv) > 1 else "target/dev-library"
audio = sys.argv[2] if len(sys.argv) > 2 else "/tmp/antools/sine.m4a"
assert "Mobile Documents" not in os.path.abspath(root), "refusing to seed the iCloud library"
shutil.rmtree(root, ignore_errors=True)
os.makedirs(f"{root}/recordings")
json.dump({"version": 1}, open(f"{root}/library.json", "w"))
open(f"{root}/hotwords.txt", "w").write("鲲穹\n栖梧\n祁砚\n")
tz = datetime.timezone(datetime.timedelta(hours=8))
now = datetime.datetime.now(tz)
random.seed(7)
lines = [
    ("1", "我们今天主要过一下鲲穹项目 Q4 的预算。"), ("2", "好的，GPU 这块预算我觉得还是偏紧。"),
    ("1", "那你周五前给一个详细的方案吧。"), ("3", "研发这边需要再加两台训练机。"),
    ("2", "我同意，但是要先跟财务确认额度。"), ("1", "那就这么定，下周一再碰一次。"),
] * 6
TEMPLATES = ["meeting", "memo", "interview", "lecture", None]
n_summaries = 0
tags_pool = ["周会", "预算", "鲲穹", "访谈", "Meeting", "招聘", "一对一", "产品评审", "客户"]

def stage(state, run="", holder=None, hb=None, err=""):
    return {"state": state, "error": err, "run_id": run, "holder": holder, "heartbeat_at": hb,
            "attempts": 0, "next_at": None, "task_id": "", "submitted_at": None}

for i in range(20):
    t = now - datetime.timedelta(hours=7 * i + random.randint(0, 5))
    rid = t.strftime("%Y%m%d-%H%M%S-") + "%06x" % random.randrange(1 << 24)
    d = f"{root}/recordings/{rid}"
    os.makedirs(d)
    shutil.copy(audio, f"{d}/audio.m4a")
    title = random.choice(["Q4 预算评审", "鲲穹项目周会", "候选人面试：后端", "客户访谈：栖梧", "产品评审"]) if i % 3 else f"录音 {t:%Y-%m-%d %H:%M}"
    meta = {"title": title, "title_manual": False, "created_at": t.isoformat(), "duration_ms": random.randint(60, 5400) * 1000,
            "source": "imported" if i % 5 == 4 else "recorded", "mime": "audio/mp4",
            "tags": random.sample(tags_pool, random.randint(0, 3)), "summary_context": "", "origin_device": "seed", "recovered": i == 6}
    run, srun = uuid.uuid4().hex, uuid.uuid4().hex
    job = {"transcription": stage("idle"), "summary": stage("idle")}
    if i % 4 != 3:
        job["transcription"] = stage("done", run)
        utts, ms = [], 0
        for sp, text in lines[: random.randint(8, len(lines))]:
            dur = 1500 + 120 * len(text)
            utts.append({"start_ms": ms, "end_ms": ms + dur, "speaker": sp, "text": text}); ms += dur + 300
        json.dump({"run_id": run, "utterances": utts, "text": "".join(u["text"] for u in utts), "raw": {}}, open(f"{d}/transcript.json", "w"), ensure_ascii=False)
        if i % 2 == 0:
            json.dump({"transcript_run": run, "speaker_names": {"2": "老张"}, "me": "1", "overrides": {"1": "好的，GPU 这块的预算我觉得偏紧。"}}, open(f"{d}/edits.json", "w"), ensure_ascii=False)
        if i % 3 != 2:
            job["summary"] = stage("done", srun)
            summ = {"title": title, "summary": "这次会议讨论了鲲穹项目第四季度的预算安排，重点是 GPU 训练资源。\n\n老张认为 GPU 预算偏紧，研发希望再增加两台训练机；你要求先拿出详细方案，再与财务确认额度。\n\n最终约定你周五前给出方案，下周一再碰一次。",
                    "key_points": ["GPU 预算偏紧", "研发需要两台训练机"], "conclusions": ["下周一再开一次会确认"],
                    "action_items": [{"task": "整理 GPU 采购方案", "owner": "老张", "due": "", "mine": False},
                                     {"task": "给出详细预算方案", "owner": "你", "due": "周五（2026-11-13）", "mine": True}],
                    "attention": ["老张希望你周五前给出方案，这是对你的明确期待。"],
                    "model": "deepseek-flash", "transcript_run": run, "run_id": srun, "created_at": now.isoformat()}
            # Cycle through the summary templates; None = an old summary
            # written before templates existed (shown as Meeting).
            tpl = TEMPLATES[n_summaries % len(TEMPLATES)]
            n_summaries += 1
            if tpl:
                summ["template"] = tpl
                meta["summary_template"] = tpl
            json.dump(summ, open(f"{d}/summary.json", "w"), ensure_ascii=False)
    if i == 1:
        job["summary"] = stage("running", srun, {"device_id": "other", "device_name": "办公室 iMac"}, now.astimezone(datetime.timezone.utc).isoformat())
    if i == 2:
        old = (now - datetime.timedelta(minutes=40)).astimezone(datetime.timezone.utc).isoformat()
        job["transcription"] = stage("running", uuid.uuid4().hex, {"device_id": "other", "device_name": "办公室 iMac"}, old)
    if i == 5:
        job["summary"] = stage("failed", srun, err="DeepSeek 返回错误（402）：Insufficient Balance")
    json.dump(meta, open(f"{d}/meta.json", "w"), ensure_ascii=False)
    json.dump(job, open(f"{d}/job.json", "w"), ensure_ascii=False)
    if i == 9:
        open(f"{d}/meta.json", "w").write("{not json")
print("seeded", root)
