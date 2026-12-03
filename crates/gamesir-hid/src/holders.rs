use std::fs;
use std::path::Path;

/// Other processes holding `devnode` open, as `(pid, comm)` sorted by pid.
/// The calling process is excluded; unreadable processes are skipped.
pub fn other_holders(devnode: &Path) -> Vec<(u32, String)> {
    let target = fs::canonicalize(devnode).unwrap_or_else(|_| devnode.to_path_buf());
    let own = std::process::id();
    let Ok(procs) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut holders: Vec<(u32, String)> = procs
        .filter_map(|e| {
            let e = e.ok()?;
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            if pid == own {
                return None;
            }
            let holds = fs::read_dir(e.path().join("fd"))
                .ok()?
                .filter_map(Result::ok)
                .any(|fd| fs::read_link(fd.path()).is_ok_and(|link| link == target));
            if !holds {
                return None;
            }
            let comm = fs::read_to_string(e.path().join("comm")).unwrap_or_default();
            Some((pid, comm.trim_end().to_owned()))
        })
        .collect();
    holders.sort_unstable();
    holders
}
