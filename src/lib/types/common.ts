// WS-6：本文件由 src/lib/types.ts 按域机械拆分（common）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。




/** 目标版本：cn=国内版（WorkBuddy），global=国际版（WorkBuddy AI）。缺省一律按 "cn" 处理。 */
export type Region = "cn" | "global";


/**
 * 统计查询范围：`cn` / `global` 单版，`all` 为两版合并。
 * 与「实体归属」的 `Region` 正交 —— `"all"` 只出现在查询范围，绝不出现在实体归属字段。
 */
export type RegionFilter = Region | "all";


/** 认证文件 domain 与目标 region 不符时的结构化信息（安全红线 F）。 */
export interface RegionMismatch {
  /** 实际读到的登录域，如 "www.workbuddy.ai"。 */
  actualDomain: string;
  /** 期望的认证文件名，如 "workbuddy-desktop.info"。 */
  expectedFile: string;
  /** 期望的路径覆盖环境变量名，如 "WORKBUDDY_AUTH_FILE"。 */
  envVar: string;
  actualRegion?: Region;
  expectedRegion?: Region;
}


export interface AppStatus {
  running: boolean;
  authFile: string;
  current: {
    uid: string | null;
    nickname: string | null;
    email: string | null;
  } | null;
  appPath: string;
  version: string;
  /** 该 region 客户端是否已安装（后端探测；缺省时前端按登录态/账号库兜底判定）。 */
  installed?: boolean;
  /** 认证文件 domain 与目标 region 不符时返回（缺省表示无冲突）。 */
  regionMismatch?: RegionMismatch | null;
  /** 该状态对应的 region（后端 region 化后返回；缺省视为 "cn"）。 */
  region?: Region;
}
