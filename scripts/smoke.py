#!/usr/bin/env python3
"""LitHub 冒烟测试：CLI / HTTP / MCP 三条入口跑同一批断言。

用法（在仓库根目录）：
    python scripts/smoke.py                 # 用 target/release/lithub.exe
    python scripts/smoke.py path/to/lithub.exe

全部在临时数据目录里跑，不碰真实库。退出码 0 = 全过，1 = 有失败。
"""
from __future__ import annotations

import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from urllib.parse import quote
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "release" / "lithub.exe"

PASS, FAIL = [], []


def check(name: str, ok: bool, detail: str = "") -> None:
    (PASS if ok else FAIL).append(name)
    print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"   <- {detail}" if not ok and detail else ""))


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Cli:
    def __init__(self, data_dir: str):
        self.data_dir = data_dir

    def run(self, *args: str, expect: int = 0):
        r = subprocess.run(
            [str(EXE), "--data-dir", self.data_dir, *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
        )
        return r

    def json(self, *args: str, expect: int = 0):
        r = self.run(*args)
        if r.returncode != expect:
            raise AssertionError(f"{args} exit={r.returncode} {r.stderr[:300]}")
        return json.loads(r.stdout) if r.stdout.strip() else None


def main() -> int:
    if not EXE.is_file():
        print(f"找不到可执行文件：{EXE}\n先 cargo build --release")
        return 1

    data = tempfile.mkdtemp(prefix="lithub_smoke_")
    cli = Cli(data)

    # ---------- 项目 ----------
    pid = cli.json("new-project", "--name", "冒烟库", "--description", "研究问题：X；检索：Y")["project_id"]
    check("新建项目返回 project_id", bool(pid))
    check("项目说明落盘", (Path(data) / "projects" / pid / "README.md").is_file())
    check("说明文件只读", not os.access(Path(data) / "projects" / pid / "README.md", os.W_OK))

    cli.json("update-project", "--project", pid, "--description", "只改说明不动名字")
    proj = [p for p in cli.json("projects")["projects"] if p["project_id"] == pid][0]
    check("只改 description 时名字不变", proj["name"] == "冒烟库", proj)
    check("空 patch 被拒", cli.run("update-project", "--project", pid).returncode != 0)

    # ---------- 导入 ----------
    items = [
        {"title": "Paper A", "doi": "10.1/a", "year": 2020, "venue": "JAMA"},
        {"title": "Paper B", "doi": "10.1/b", "year": 2021, "venue": "Thorax"},
        {"title": "Paper C", "doi": "10.1/c", "year": 2022, "venue": "JAMA"},
        {"title": "用标题去重的一篇", "year": 2023},
        {"title": "  ", "doi": "10.1/blank"},
    ]
    f = Path(data) / "items.json"
    f.write_text(json.dumps(items, ensure_ascii=False), encoding="utf-8")
    imp = cli.json("import", "--project", pid, "--file", str(f), "--source", "search: s01 / 2026-12-04")
    check("导入插入 4 篇（空标题跳过）", imp["inserted"] == 4 and imp["skipped"] == 1, imp)
    imp2 = cli.json("import", "--project", pid, "--file", str(f), "--source", "search: s01 / 2026-12-04")
    check("重复导入不新增", imp2["inserted"] == 0 and imp2["skipped"] >= 4, imp2)

    papers = cli.json("papers", "--project", pid)["items"]
    pids = {p["title"]: p["paper_id"] for p in papers}
    check("列表返回 4 篇", len(papers) == 4, len(papers))

    # ---------- 列表筛选 ----------
    q = lambda *a: cli.json("papers", "--project", pid, *a)
    check("q 命中标题", len(q("--q", "Paper")["items"]) == 3)
    check("venue 过滤", len(q("--venue", "JAMA")["items"]) == 2)
    check("year 区间", len(q("--year-from", "2021", "--year-to", "2022")["items"]) == 2)
    check("offset/limit", len(q("--limit", "2", "--offset", "2")["items"]) == 2)
    check("order title 生效", q("--order", "title", "--limit", "1")["items"][0]["title"] == "Paper A")

    # ---------- 标签 ----------
    c1 = cli.json("new-tag", "--project", pid, "--name", "01_效应量", "--note", "装什么：A；边界：B")
    c2 = cli.json("new-tag", "--project", pid, "--name", "02_建模")
    check("新建标签带 note", c1.get("note", "").startswith("装什么"))
    cli.json("update-tag", "--project", pid, "--tag", "01_效应量", "--note", "改过的说明")
    tags = cli.json("tags", "--project", pid)["items"]
    check("update-tag 可只改 note", [t for t in tags if t["category_id"] == c1["category_id"]][0]["note"] == "改过的说明")
    check("重名标签被拒", cli.run("new-tag", "--project", pid, "--name", "01_效应量").returncode != 0)

    a, b = pids["Paper A"], pids["Paper B"]
    cli.json("tag-papers", "--project", pid, "--tag", "01_效应量", "--papers", f"{a},{b}")
    n1 = [t for t in cli.json("tags", "--project", pid)["items"] if t["category_id"] == c1["category_id"]][0]["paper_count"]
    check("标签篇数 = 2", n1 == 2, n1)
    cli.json("tag-papers", "--project", pid, "--tag", "01_效应量", "--papers", b, "--mode", "remove")
    n2 = [t for t in cli.json("tags", "--project", pid)["items"] if t["category_id"] == c1["category_id"]][0]["paper_count"]
    check("remove 后篇数 = 1", n2 == 1, n2)
    check("按标签筛文献（写名字）", len(q("--category", "01_效应量")["items"]) == 1)
    check("标签写错要报错而不是返回空", cli.run("papers", "--project", pid, "--category", "不存在的标签").returncode != 0)
    cid1 = c1["category_id"]
    check("按标签筛文献（写 ID）", len(q("--category", cid1)["items"]) == 1)

    # ---------- 标注与 schema ----------
    ann = {"values": {"status": "included", "score": 3}, "model": "smoke"}
    ann_file = Path(data) / "ann.json"
    ann_file.write_text(json.dumps(ann, ensure_ascii=False), encoding="utf-8")
    cli.json("attach", "--project", pid, a, "--kind", "screen.status", "--file", str(ann_file))
    kinds = {k["kind"]: k for k in cli.json("annotations", "--project", pid)["kinds"]}
    check("写标注后可列出", "screen.status" in kinds)

    schema = {"kind": "screen.status", "fields": [{"key": "status", "type": "enum",
              "options": ["included", "excluded"], "required": True}]}
    sf = Path(data) / "schema.json"
    sf.write_text(json.dumps(schema), encoding="utf-8")
    cli.json("schema", "--project", pid, "--file", str(sf))
    bad = Path(data) / "bad.json"
    bad.write_text(json.dumps({"values": {"status": "maybe"}}, ensure_ascii=False), encoding="utf-8")
    check("schema 校验拦下非法枚举", cli.run("attach", "--project", pid, a, "--kind", "screen.status", "--file", str(bad)).returncode != 0)
    check("按标注筛选", len(q("--annotation", "screen.status")["items"]) == 1)
    check("按缺标注筛选", len(q("--missing-annotation", "screen.status")["items"]) == 3)

    # ---------- 产物 ----------
    pdf = Path(data) / "a.pdf"
    pdf.write_bytes(b"%PDF-1.4\n" + b"0" * 2000)
    r = cli.json("attach", "--project", pid, a, "--kind", "pdf", "--file", str(pdf))
    check("attach pdf 后 missing 里没有 pdf", "pdf" not in r["missing"], r)
    (Path(data) / "bad.pdf").write_bytes(b"not a pdf")
    check("非 PDF 被拒", cli.run("attach", "--project", pid, b, "--kind", "pdf", "--file", str(Path(data) / "bad.pdf")).returncode != 0)
    md = Path(data) / "a.md"
    md.write_text("# 标题\n\n正文 ![](images/f1.png)\n", encoding="utf-8")
    cli.json("attach", "--project", pid, a, "--kind", "markdown", "--file", str(md))
    png = Path(data) / "f1.png"
    png.write_bytes(b"\x89PNG\r\n\x1a\n" + b"0" * 200)
    cli.json("attach", "--project", pid, a, "--kind", "image", "--name", "f1.png", "--file", str(png))
    paper = cli.json("paper", "--project", pid, a)
    check("单篇详情含 markdown", "标题" in (paper.get("markdown") or ""), list(paper)[:6])
    check("图片列表", [i["name"] for i in cli.json("paper", "--project", pid, a).get("images", [])] == ["f1.png"])
    ov = cli.json("overview", "--project", pid)
    check("overview 计入 pdf/parsed", ov["with_pdf"] == 1 and ov["parsed"] == 1, ov)

    # ---------- 体检 ----------
    check("干净库体检 ok", cli.json("doctor", "--project", pid)["ok"] is True)
    gone = Path(data) / "projects" / pid / "papers" / b / "source.pdf"
    gone.parent.mkdir(parents=True, exist_ok=True)
    gone.write_bytes(b"%PDF-1.4\n" + b"0" * 2000)     # 文件在、没记录
    d = cli.json("doctor", "--project", pid, expect=2)
    check("发现 unrecorded_file", any(i["problem"] == "unrecorded_file" for i in d["issues"]), d["issues"])
    (Path(data) / "projects" / pid / "papers" / "p_orphan").mkdir()
    d = cli.json("doctor", "--project", pid, expect=2)
    orph = [i for i in d["issues"] if i["problem"] == "orphan_dir"]
    check("孤儿目录只计一次", len(orph) == 1, len(orph))
    check("issue_count 与实际条数一致", d["issue_count"] == len(d["issues"]), (d["issue_count"], len(d["issues"])))
    d = cli.json("doctor", "--project", pid, "--fix", expect=2)
    check("孤儿目录修不掉，退出码 2", d["ok"] is False)
    (Path(data) / "projects" / pid / "papers" / "p_orphan").rmdir()
    check("修复后可清理干净", cli.json("doctor", "--project", pid)["ok"] is True)

    # ---------- 检索记录 ----------
    cli.json("add-search-run", "--project", pid, "--name", "s01", "--database", "PubMed",
             "--query", "pollen AND asthma", "--executed-at", "2026-12-04",
             "--hits", "100", "--retrieved", "90", "--note", "入集 80")
    runs = cli.json("search-runs", "--project", pid)["items"]
    check("检索记录写入", len(runs) == 1 and runs[0]["hits"] == 100, runs)
    # 命中数改错、检索式后补：必须能原地改，不能删了重加（会打乱顺序）
    cli.json("add-search-run", "--project", pid, "--name", "s02", "--hits", "50")
    cli.json("update-search-run", "--project", pid, "--run", "s01", "--hits", "120")
    cli.json("update-search-run", "--project", pid, "--run", "s02", "--query", "pollen AND rhinitis")
    runs = {r["name"]: r for r in cli.json("search-runs", "--project", pid)["items"]}
    check("update-search-run 改命中数", runs["s01"]["hits"] == 120, runs["s01"])
    check("update-search-run 补检索式", runs["s02"]["query"] == "pollen AND rhinitis", runs["s02"])
    check("改完顺序不变", [r["name"] for r in cli.json("search-runs", "--project", pid)["items"]] == ["s01", "s02"])
    check("改不存在的记录报错", cli.run("update-search-run", "--project", pid, "--run", "s99", "--hits", "1").returncode != 0)

    # ---------- 说明渲染 ----------
    readme = (Path(data) / "projects" / pid / "README.md").read_text(encoding="utf-8")
    check("说明含总库说明", "只改说明不动名字" in readme)
    check("说明含子库 note", "改过的说明" in readme)
    check("说明含检索式", "pollen AND asthma" in readme)
    check("说明含实时统计", "| 已有 PDF | 2 |" in readme, [l for l in readme.splitlines() if "PDF |" in l][:3])

    # ---------- HTTP ----------
    port = free_port()
    srv = subprocess.Popen([str(EXE), "--data-dir", data, "serve", "--port", str(port)],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    base = f"http://127.0.0.1:{port}"
    try:
        for _ in range(40):
            try:
                urllib.request.urlopen(base + "/api/v1/health", timeout=1).read()
                break
            except Exception:
                time.sleep(0.1)

        def req(method, path, body=None):
            payload = json.dumps(body, ensure_ascii=False).encode() if body is not None else None
            r = urllib.request.Request(base + path, data=payload, method=method,
                                       headers={"Content-Type": "application/json"})
            try:
                with urllib.request.urlopen(r, timeout=15) as x:
                    return x.status, json.loads(x.read().decode() or "null")
            except urllib.error.HTTPError as e:
                return e.code, json.loads(e.read().decode() or "null")

        st, health = req("GET", "/api/v1/health")
        check("HTTP health", st == 200 and health["status"] == "ok")
        st, html = 200, urllib.request.urlopen(base + "/", timeout=10).read().decode()
        check("管理页可打开", "一致性体检" in html, len(html))
        st, g = req("GET", f"/api/v1/projects/{pid}/guide")
        check("HTTP guide", st == 200 and "只改说明不动名字" in g["markdown"])
        st, ov2 = req("GET", f"/api/v1/projects/{pid}/overview")
        check("HTTP overview 与 CLI 一致", ov2["total_papers"] == ov["total_papers"])
        st, _ = req("PATCH", f"/api/v1/projects/{pid}", {"description": "HTTP 改的说明"})
        check("HTTP 只给 description 可改", st == 200)
        st, _ = req("POST", f"/api/v1/projects/{pid}/doctor")
        check("HTTP doctor 无 body 可跑", st == 200)
        st, _ = req("POST", f"/api/v1/projects/{pid}/categories", {"name": "01_效应量"})
        check("HTTP 重名标签 400", st == 400, st)
        st, lst = req("GET", f"/api/v1/projects/{pid}/papers?category=" + quote("01_效应量"))
        check("HTTP ?category= 写标签名也认", st == 200 and lst["total"] == 1, (st, lst.get("total")))
        st, lst = req("GET", f"/api/v1/projects/{pid}/papers?category_id={c1['category_id']}")
        check("HTTP ?category_id= 写 ID 也认", st == 200 and lst["total"] == 1, (st, lst.get("total")))
        st, _ = req("POST", f"/api/v1/projects/{pid}/papers/assign",
                    {"paper_ids": [b], "category_ids": ["01_效应量"], "mode": "add"})
        check("HTTP 打标签也认标签名", st == 200, st)
        st, body = None, None
        with urllib.request.urlopen(f"{base}/api/v1/projects/{pid}/papers/{a}/file?kind=pdf", timeout=10) as x:
            st, body = x.status, x.read()
        check("HTTP 取 PDF 返回原始字节", st == 200 and body.startswith(b"%PDF-"), (st, body[:8] if body else None))
        st, _ = req("GET", f"/api/v1/projects/{pid}/nope")
        check("不存在的项目 404/400", st >= 400, st)

        # 管理页的检索记录面板走这几个接口：新增 / 改 / 清空 / 删
        st, run = req("POST", f"/api/v1/projects/{pid}/search-runs",
                      {"name": "s03", "database": "Scopus", "query": "TITLE-ABS-KEY(x)", "hits": 7})
        check("HTTP 新增检索记录", st == 200 and run["hits"] == 7, (st, run))
        st, run2 = req("PATCH", f"/api/v1/projects/{pid}/search-runs/{run['run_id']}", {"hits": None})
        check("HTTP 检索记录可清空数字", st == 200 and run2["hits"] is None, (st, run2))
        st, run3 = req("PATCH", f"/api/v1/projects/{pid}/search-runs/s03", {"note": "按名称改"})
        check("HTTP PATCH 检索记录认名称", st == 200 and run3["note"] == "按名称改", (st, run3))
        st, run4 = req("PATCH", f"/api/v1/projects/{pid}/search-runs/s03", {"database": "WoS"})
        check("HTTP 改一个字段不动其他字段", st == 200 and run4["query"] == "TITLE-ABS-KEY(x)" and run4["hits"] is None, (st, run4))
        st, _ = req("PATCH", f"/api/v1/projects/{pid}/search-runs/s03", {"hits": -1})
        check("HTTP 负数命中 400", st == 400, st)
        st, lst = req("GET", f"/api/v1/projects/{pid}/search-runs")
        check("HTTP 检索记录顺序不变", [r["name"] for r in lst["items"]] == ["s01", "s02", "s03"],
              [r["name"] for r in lst["items"]])
        st, _ = req("DELETE", f"/api/v1/projects/{pid}/search-runs/{run['run_id']}")
        check("HTTP 删除检索记录", st == 200, st)
    finally:
        srv.terminate()
        try:
            srv.wait(timeout=5)
        except Exception:
            srv.kill()

    # ---------- MCP ----------
    proc = subprocess.Popen([str(EXE), "--data-dir", data, "mcp"],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.DEVNULL, text=True, encoding="utf-8")

    def rpc(obj):
        proc.stdin.write(json.dumps(obj, ensure_ascii=False) + "\n")
        proc.stdin.flush()
        return json.loads(proc.stdout.readline())

    def call(name, **kw):
        r = rpc({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                 "params": {"name": name, "arguments": kw}})
        txt = r["result"]["content"][0]["text"]
        return r["result"].get("isError", False), txt

    try:
        rpc({"jsonrpc": "2.0", "id": 1, "method": "initialize",
             "params": {"protocolVersion": "2024-11-05"}})
        tools = [t["name"] for t in rpc({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})["result"]["tools"]]
        check("MCP 工具数 23", len(tools) == 23, len(tools))
        err, txt = call("hub_guide", project=pid)
        check("MCP guide", not err and "HTTP 改的说明" in json.loads(txt)["markdown"], txt[:120])
        err, txt = call("hub_overview", project=pid)
        check("MCP overview", not err and json.loads(txt)["total_papers"] == 4)
        err, txt = call("hub_doctor", project=pid)
        check("MCP doctor", not err and json.loads(txt)["ok"] is True)
        err, txt = call("hub_update_project", project=pid, description="MCP 改的说明")
        check("MCP 改说明", not err)
        err, txt = call("hub_find_papers", project=pid, q="Paper")
        check("MCP 检索", not err and len(json.loads(txt)["items"]) == 3, txt[:120])
    finally:
        proc.terminate()

    # ---------- 删除标签 ----------
    cli.json("new-tag", "--project", pid, "--name", "临时_待删")
    cli.json("delete-tag", "--project", pid, "--tag", "临时_待删")
    names = [t["name"] for t in cli.json("tags", "--project", pid)["items"]]
    check("delete-tag 按名字删掉", "临时_待删" not in names, names)
    check("删标签不动文献", len(cli.json("papers", "--project", pid)["items"]) == 4)
    check("删不存在的标签报错", cli.run("delete-tag", "--project", pid, "--tag", "没有这个").returncode != 0)

    # ---------- 删除 ----------
    print(f"\n通过 {len(PASS)} 项，失败 {len(FAIL)} 项   （临时库：{data}）")
    if FAIL:
        print("失败项：")
        for f_ in FAIL:
            print("  -", f_)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
