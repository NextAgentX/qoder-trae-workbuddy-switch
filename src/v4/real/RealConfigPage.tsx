/**
 * 配置与接入（真实数据）—— W7 整页重做。
 *
 * 三个真实管理分区（MCP / Skills / 插件）由 `ConfigCenterPage` 承载；
 * 旧有通用能力（项目配置、客户端接入、内容库、预设包）收进「通用能力」子分区。
 * 概览 open-diff 的高亮信号（configHighlight="wiring"）在 ConfigCenterPage 内消费。
 */
import { ConfigCenterPage } from "../features/config-center/ConfigCenterPage";

export function RealConfigPage() {
  return <ConfigCenterPage />;
}
