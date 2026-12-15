import { describe, expect, it } from "vitest";

import { retainedAuthorizations } from "@/lib/namespace-authorization";

describe("retainedAuthorizations —— 编辑授权时「保存」不缩权", () => {
  it("在册但没有账号的命名空间必须原样带回（保存一次不该把授权抹掉）", () => {
    expect(
      retainedAuthorizations(["wb-cn", "qoder-global"], ["wb-cn", "qoder-global", "trae-cn"]),
    ).toEqual(["wb-cn", "qoder-global"]);
  });

  it("不在册（已下线 / 拼错）的 id 丢掉 —— 否则后端 validate_authorization 直接拒", () => {
    expect(retainedAuthorizations(["wb-cn", "gone-ns"], ["wb-cn", "trae-cn"])).toEqual(["wb-cn"]);
  });

  it("保持原顺序，不因过滤而重排（提交给后端的数组顺序可与原授权逐字对照）", () => {
    expect(retainedAuthorizations(["trae-cn", "wb-cn"], ["wb-cn", "trae-cn"])).toEqual([
      "trae-cn",
      "wb-cn",
    ]);
  });

  it("空授权 ⇒ 空（调用方据此禁用保存按钮）", () => {
    expect(retainedAuthorizations([], ["wb-cn"])).toEqual([]);
  });
});