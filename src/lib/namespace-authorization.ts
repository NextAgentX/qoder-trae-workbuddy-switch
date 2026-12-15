/**
 * 编辑统一密钥的**命名空间授权**时：哪些旧授权要**原样带回**。
 *
 * 背景（PR #295 之后）：`/v1/models` 只列「已启用 ∩ 有账号」的命名空间，界面里无账号的
 * 命名空间被置灰、不可勾选。如果编辑对话框把「无账号」的旧授权直接过滤掉，用户点一次
 * 「保存」就会**静默缩权** —— 等他回头导入账号，那段授权已经没了，客户端清单里永远刷不出来。
 *
 * 判据因此只有一条：
 *
 * - **在册**（`registered` = `allNamespaces`）的 id 一律带回，有没有账号都带回
 *   （无账号的只是此刻不生效，授权本身是用户的决定，不该被保存动作改掉）；
 * - **不在册**（已下线 / 拼错）的 id 丢掉 —— 后端 `validate_authorization` 对不在册一律
 *   拒绝，带着它连保存都过不去。
 */
export function retainedAuthorizations(
  initial: readonly string[],
  registered: readonly string[],
): string[] {
  const known = new Set(registered);
  return initial.filter((id) => known.has(id));
}