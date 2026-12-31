// B6 物理拆分（纯搬移，语义/断言/输出格式不变）：本文件为薄入口。
// 共享读取器/helper/check 运行时与状态在 ./scope-checks/_shared.cjs；
// 340 条检查按源顺序连续拆到 ./scope-checks/checks-01..12.cjs，每个导出 register()。
const shared = require("./scope-checks/_shared.cjs");

console.log("\n作用域与平台注册表门禁\n");

const CHECK_MODULES = [
  require("./scope-checks/checks-01.cjs"),
  require("./scope-checks/checks-02.cjs"),
  require("./scope-checks/checks-03.cjs"),
  require("./scope-checks/checks-04.cjs"),
  require("./scope-checks/checks-05.cjs"),
  require("./scope-checks/checks-06.cjs"),
  require("./scope-checks/checks-07.cjs"),
  require("./scope-checks/checks-08.cjs"),
  require("./scope-checks/checks-09.cjs"),
  require("./scope-checks/checks-10.cjs"),
  require("./scope-checks/checks-11.cjs"),
  require("./scope-checks/checks-12.cjs"),
];
for (const mod of CHECK_MODULES) mod.register();

const { passed, skipped, failures, registeredCount } = shared.getSummary();
if (registeredCount !== 340) {
  console.error(`[B6] 注册 check 总数自检失败：${registeredCount} !== 340`);
  process.exit(1);
}
console.log(`[B6] 注册 check 总数自检：${registeredCount}`);
console.log(`\n${passed} passed / ${skipped || 0} skipped（旧壳已删除） / ${failures.length} failed\n`);
if (failures.length) {
  for (const f of failures) console.error(" - " + f);
  process.exit(1);
}
