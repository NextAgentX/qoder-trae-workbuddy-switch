import { describe, expect, it } from "vitest";

import { emptyV4Policies, type V4ConfigProject, type V4Policies } from "@/lib/api/policies";
import {
  addProject,
  buildSavePolicies,
  configFromPolicies,
  createProject,
  deepMerge,
  deriveInheritance,
  emptyConfig,
  mergeLayers,
  parseJsonObject,
  previewEffectiveJson,
  removeProject,
  setActiveProject,
  summarizeJsonValue,
  updateProject,
  validateProjectForm,
} from "../config-profile-logic";

function project(over: Partial<V4ConfigProject> = {}): V4ConfigProject {
  return {
    id: "proj_1",
    name: "demo",
    path: "D:\\code\\demo",
    profile: JSON.stringify({ model: "wb-cn/base", mcpServers: ["fs"], middleware: { a: { enabled: true } } }),
    overlay: JSON.stringify({ model: "wb-cn/over", middleware: { b: { enabled: false } } }),
    ...over,
  };
}

describe("parseJsonObject", () => {
  it("接受合法 JSON 对象", () => {
    expect(parseJsonObject('{"a":1}')).toEqual({ ok: true, value: { a: 1 } });
  });

  it("拒绝空文本", () => {
    const r = parseJsonObject("   ");
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toContain("为空");
  });

  it("拒绝语法错误并给出中文报错", () => {
    const r = parseJsonObject('{ "a": }');
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toContain("JSON 语法错误");
  });

  it("拒绝数组 / 标量 / null 顶层", () => {
    expect(parseJsonObject("[1,2]").ok).toBe(false);
    expect(parseJsonObject('"x"').ok).toBe(false);
    expect(parseJsonObject("42").ok).toBe(false);
    expect(parseJsonObject("null").ok).toBe(false);
  });
});

describe("项目增删与切换", () => {
  it("validateProjectForm 要求名称与路径", () => {
    expect(validateProjectForm("", "D:\\x")).toContain("名称");
    expect(validateProjectForm("demo", "  ")).toContain("路径");
    expect(validateProjectForm("demo", "D:\\x")).toBeNull();
  });

  it("createProject 生成唯一 id 与合法初始文本", () => {
    const existing = [project({ id: "proj_1" })];
    const a = createProject({ name: "a", path: "D:\\a" }, existing);
    const b = createProject({ name: "b", path: "D:\\b" }, existing);
    expect(a.id).not.toBe(b.id);
    expect(a.id).not.toBe("proj_1");
    expect(parseJsonObject(a.profile).ok).toBe(true);
    expect(parseJsonObject(a.overlay).ok).toBe(true);
    expect(a.name).toBe("a");
  });

  it("addProject 追加且不改原数组", () => {
    const cfg = emptyConfig();
    const next = addProject(cfg, project());
    expect(next.projects).toHaveLength(1);
    expect(cfg.projects).toHaveLength(0);
  });

  it("setActiveProject 绑定 / 解绑 / 未知 id 不改动", () => {
    const cfg = addProject(emptyConfig(), project());
    expect(setActiveProject(cfg, "proj_1").activeProject).toBe("proj_1");
    expect(setActiveProject(cfg, "").activeProject).toBe("");
    expect(setActiveProject(cfg, "nope").activeProject).toBe("");
  });

  it("removeProject 删除项目并在删当前绑定时解除 activeProject", () => {
    const cfg = setActiveProject(addProject(emptyConfig(), project()), "proj_1");
    const next = removeProject(cfg, "proj_1");
    expect(next.projects).toHaveLength(0);
    expect(next.activeProject).toBe("");
  });

  it("updateProject 只改目标项目的指定字段", () => {
    const cfg = addProject(emptyConfig(), project());
    const next = updateProject(cfg, "proj_1", { name: "renamed" });
    expect(next.projects[0].name).toBe("renamed");
    expect(next.projects[0].path).toBe("D:\\code\\demo");
  });
});

describe("mergeLayers / deepMerge", () => {
  it("overlay 顶层覆盖、嵌套对象深度合并、数组整体覆盖", () => {
    const merged = deepMerge(
      { model: "base", middleware: { a: { enabled: true }, keep: 1 }, mcpServers: ["fs"] },
      { model: "over", middleware: { b: { enabled: false } }, mcpServers: ["play"] },
    ) as Record<string, unknown>;
    expect(merged.model).toBe("over");
    expect(merged.mcpServers).toEqual(["play"]);
    expect((merged.middleware as Record<string, unknown>).a).toEqual({ enabled: true });
    expect((merged.middleware as Record<string, unknown>).b).toEqual({ enabled: false });
    expect((merged.middleware as Record<string, unknown>).keep).toBe(1);
  });

  it("mergeLayers 两层都合法时给出 merged", () => {
    const r = mergeLayers('{"model":"a"}', '{"model":"b"}');
    expect(r.errors).toEqual([]);
    expect(r.merged?.model).toBe("b");
  });

  it("mergeLayers 非法层收集错误且 merged 为 null", () => {
    const r = mergeLayers('{"model":"a"}', "{bad");
    expect(r.merged).toBeNull();
    expect(r.errors.join(" ")).toContain("个人覆写");
  });
});

describe("deriveInheritance", () => {
  it("无项目时返回空行", () => {
    const r = deriveInheritance(null);
    expect(r.rows).toEqual([]);
    expect(r.basis).toContain("v4-policies.json");
  });

  it("model 行体现 overlay 覆盖，middleware 行体现合并", () => {
    const r = deriveInheritance(project());
    const model = r.rows.find((x) => x.key === "model");
    const mw = r.rows.find((x) => x.key === "middleware");
    expect(model?.profileSummary).toContain("wb-cn/base");
    expect(model?.overlaySummary).toContain("wb-cn/over");
    expect(model?.effectiveSummary).toContain("wb-cn/over");
    expect(model?.state).toBe("ok");
    expect(mw?.effectiveSummary).toContain("a:开");
    expect(mw?.effectiveSummary).toContain("b:关");
  });

  it("两层都未声明的键标记 empty", () => {
    const p = project({ profile: "{}", overlay: "{}" });
    const r = deriveInheritance(p);
    const prompts = r.rows.find((x) => x.key === "prompts");
    expect(prompts?.state).toBe("empty");
    expect(prompts?.effectiveSummary).toBe("未声明");
  });

  it("JSON 非法时标记 error 且不伪造生效值", () => {
    const p = project({ profile: "{bad" });
    const r = deriveInheritance(p);
    expect(r.profileError).toContain("JSON 语法错误");
    expect(r.rows.every((x) => x.state === "error")).toBe(true);
  });

  it("previewEffectiveJson 合法时输出美化 JSON，非法时返回错误", () => {
    const ok = previewEffectiveJson(project());
    expect(ok.ok).toBe(true);
    if (ok.ok) expect(JSON.parse(ok.json).model).toBe("wb-cn/over");
    const bad = previewEffectiveJson(project({ overlay: "nope" }));
    expect(bad.ok).toBe(false);
  });
});

describe("summarizeJsonValue", () => {
  it("覆盖常见形状", () => {
    expect(summarizeJsonValue(undefined)).toBe("未声明");
    expect(summarizeJsonValue("")).toBe("空字符串");
    expect(summarizeJsonValue([1, 2])).toContain("2 项");
    expect(summarizeJsonValue({ a: { enabled: true } })).toContain("a:开");
  });
});

describe("configFromPolicies / buildSavePolicies", () => {
  it("缺 config 段时回退空结构", () => {
    const policies = emptyV4Policies();
    delete (policies as Partial<V4Policies>).config;
    const cfg = configFromPolicies(policies);
    expect(cfg.activeProject).toBe("");
    expect(cfg.projects).toEqual([]);
  });

  it("buildSavePolicies 只替换 config，保留其它段", () => {
    const latest = emptyV4Policies();
    latest.routing.rules.push({
      id: "r1", order: 1, name: "n", enabled: true, when: [], then: [],
    });
    latest.automation.autoRules.push({ id: "a1", name: "a", on: true, when: "w", action: "x" });
    latest.privacy.maskOn = true;
    latest.ui.compact = true;
    latest.agentPlugins.enabled = { "wb-cn": false };

    const nextConfig = setActiveProject(addProject(emptyConfig(), project()), "proj_1");
    const next = buildSavePolicies(latest, nextConfig);

    expect(next.config.activeProject).toBe("proj_1");
    expect(next.config.projects).toHaveLength(1);
    expect(next.routing.rules).toHaveLength(1);
    expect(next.automation.autoRules).toHaveLength(1);
    expect(next.privacy.maskOn).toBe(true);
    expect(next.ui.compact).toBe(true);
    expect(next.agentPlugins.enabled["wb-cn"]).toBe(false);
    // 原对象不被原地修改
    expect(latest.config.activeProject).toBe("");
  });
});
