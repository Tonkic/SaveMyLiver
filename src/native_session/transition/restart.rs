//! Only run after a confirmed, read-back registry commit. The transaction
//! receipt is owned by the adapter and is never accepted from UI or MCP.
use anyhow::{Context, Result};

pub(super) trait Cycle {
    fn stop_original(&mut self) -> Result<()>;
    fn start_target(&mut self) -> Result<()>;
    fn verify_target(&mut self) -> Result<()>;
    fn revert_config(&mut self) -> Result<()>;
    fn recover_original(&mut self) -> Result<()>;
    fn verify_original(&mut self) -> Result<()>;
    fn finish(&mut self) -> Result<()>;
}

pub(super) fn apply(host: &mut impl Cycle) -> Result<()> {
    let attempt = host
        .stop_original()
        .and_then(|_| host.start_target())
        .and_then(|_| host.verify_target());
    if let Err(failure) = attempt {
        // Never start anything from a configuration that we could not identify.
        let rollback = host
            .revert_config()
            .and_then(|_| host.recover_original())
            .and_then(|_| host.verify_original())
            .and_then(|_| host.finish());
        return match rollback {
            Ok(()) => Err(failure.context("切换失败，已回滚并核实原配置、服务及组件")),
            Err(e) => Err(failure.context(format!(
                "切换失败，回滚未确认：{e:#}。请在本机核对服务和配置，不要重复提交或直接重启"
            ))),
        };
    }
    // An uncertain final commit must not trigger a second service restart.
    host.finish()
        .context("新服务已验证，但待重启标记处理未确认；请刷新并核对配置，不要重复提交")
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake {
        fail: Vec<&'static str>,
        calls: Vec<&'static str>,
    }
    impl Fake {
        fn step(&mut self, name: &'static str) -> Result<()> {
            self.calls.push(name);
            anyhow::ensure!(!self.fail.contains(&name), "{name}");
            Ok(())
        }
    }
    impl Cycle for Fake {
        fn stop_original(&mut self) -> Result<()> {
            self.step("stop")
        }
        fn start_target(&mut self) -> Result<()> {
            self.step("start")
        }
        fn verify_target(&mut self) -> Result<()> {
            self.step("verify")
        }
        fn revert_config(&mut self) -> Result<()> {
            self.step("revert")
        }
        fn recover_original(&mut self) -> Result<()> {
            self.step("recover")
        }
        fn verify_original(&mut self) -> Result<()> {
            self.step("old")
        }
        fn finish(&mut self) -> Result<()> {
            self.step("finish")
        }
    }
    #[test]
    fn only_verified_runtime_can_finish_without_a_reboot() {
        for fail in [vec![], vec!["finish"]] {
            let mut fake = Fake {
                fail,
                calls: vec![],
            };
            assert_eq!(apply(&mut fake).is_ok(), fake.fail.is_empty());
            assert_eq!(fake.calls, ["stop", "start", "verify", "finish"]);
        }
    }
    #[test]
    fn rollback_is_bound_to_own_commit_and_never_loops() {
        for failure in ["stop", "start", "verify"] {
            for (fail, expected) in [
                ("none", vec!["revert", "recover", "old", "finish"]),
                ("revert", vec!["revert"]),
                ("recover", vec!["revert", "recover"]),
                ("old", vec!["revert", "recover", "old"]),
                ("finish", vec!["revert", "recover", "old", "finish"]),
            ] {
                let mut fake = Fake {
                    fail: vec![failure, fail],
                    calls: vec![],
                };
                let error = apply(&mut fake).unwrap_err().to_string();
                assert_eq!(error.contains("已回滚并核实"), fail == "none");
                let position = fake.calls.iter().position(|n| *n == failure).unwrap();
                assert_eq!(&fake.calls[position + 1..], expected.as_slice());
            }
        }
    }
}
