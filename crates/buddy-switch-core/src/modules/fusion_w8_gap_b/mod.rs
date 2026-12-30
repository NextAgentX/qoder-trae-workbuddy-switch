//! Wave 8 COMP 尾款扩展（dotenv 基准 golden 扩充、压缩模糊、余额边界、mode golden、策略轨迹基准）。
//!
//! 本目录为 B5 独占实现；所有基准夹具 JSON 经 `include_str!` 内嵌，clean checkout 即可跑。
//! 全部子模块仅测试使用，按 `#[cfg(test)]` 门控，非 test lib 编译不产生死代码警告。

#[cfg(test)]
mod dotenv_golden;
#[cfg(test)]
mod mode_golden;
#[cfg(test)]
mod compression_fuzz;
#[cfg(test)]
mod balance_fixtures;
#[cfg(test)]
mod routing_trajectories;
#[cfg(test)]
mod extra_tests;
