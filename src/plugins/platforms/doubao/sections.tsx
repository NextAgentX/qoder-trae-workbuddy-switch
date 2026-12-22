/**
 * 豆包平台自动化分区（真实模式）。
 *
 * 豆包签到不使用内核 schedule_config.json，而是独立存储
 * `external_doubao_checkin.json`（scheduler_enabled / scheduler_time + 每账号记录）。
 * 本分区复用仓库既有、已对接后端命令的 `DoubaoCheckinCard`（概览页同源实现）：
 * - getDoubaoCheckinStatus()                  快照（排程 + 账号 + 记录）
 * - saveDoubaoCheckinSchedule(enabled, time?)  保存排程开关与时点
 * - runDoubaoCheckin(accountId, source)       手动签到 / 重试
 * - setExternalAccountAutoCheckin(provider, id, enabled) 单账号自动签到开关
 *
 * 这里不重复实现第二套签到状态渲染，避免与概览卡片漂移；未返回的数据不臆造。
 */

import { DoubaoCheckinCard } from "@/components/external-doubao-checkin";

export function DoubaoAutomationSection() {
  return <DoubaoCheckinCard />;
}
