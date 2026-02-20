use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::process::Command;
use tracing::{debug, info};

/// Manages git operations for the code optimizer.
/// All operations are relative to `workdir`.
pub struct GitManager {
    workdir: PathBuf,
    baseline_commit: Option<String>,
    /// The branch the user was on before the optimizer created its work branch.
    original_branch: Option<String>,
}

impl GitManager {
    /// Initialize the git manager: verify clean working tree, record baseline commit,
    /// and create work branch.
    pub async fn initialize(workdir: &str, branch: &str) -> Result<Self> {
        let workdir = PathBuf::from(workdir)
            .canonicalize()
            .context("Failed to resolve workdir")?;

        // Verify we're in a git repo
        let output = Command::new("git")
            .args(["rev-parse", "--git-dir"])
            .current_dir(&workdir)
            .output()
            .await
            .context("Failed to run git")?;
        if !output.status.success() {
            bail!(
                "Not a git repository: {}",
                workdir.display()
            );
        }

        // Check for clean working tree
        let output = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&workdir)
            .output()
            .await?;
        let status = String::from_utf8_lossy(&output.stdout);
        if !status.trim().is_empty() {
            bail!(
                "Working tree is not clean. Please commit or stash changes first.\n{}",
                status
            );
        }

        // Get baseline commit
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&workdir)
            .output()
            .await?;
        let baseline_commit = String::from_utf8_lossy(&output.stdout).trim().to_string();
        info!("Baseline commit: {}", baseline_commit);

        // Record the original branch before switching
        let output = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(&workdir)
            .output()
            .await?;
        let original_branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let original_branch = if original_branch.is_empty() || original_branch == "HEAD" {
            // Detached HEAD — fall back to commit hash
            None
        } else {
            Some(original_branch)
        };
        if let Some(ref b) = original_branch {
            info!("Original branch: {}", b);
        }

        // Create and checkout work branch (or reset if it exists)
        let output = Command::new("git")
            .args(["checkout", "-B", branch])
            .current_dir(&workdir)
            .output()
            .await?;
        if !output.status.success() {
            bail!(
                "Failed to create branch '{}': {}",
                branch,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        info!("Working on branch: {}", branch);

        Ok(Self {
            workdir,
            baseline_commit: Some(baseline_commit),
            original_branch,
        })
    }

    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    pub fn baseline_commit(&self) -> Option<&str> {
        self.baseline_commit.as_deref()
    }

    /// Capture the current diff from HEAD, then revert all changes.
    /// Returns the unified diff string.
    pub async fn capture_and_revert(&self) -> Result<String> {
        // Stage everything to capture new files too
        Command::new("git")
            .args(["add", "-A"])
            .current_dir(&self.workdir)
            .output()
            .await?;

        // Get diff of staged changes
        let output = Command::new("git")
            .args(["diff", "--cached"])
            .current_dir(&self.workdir)
            .output()
            .await?;
        let diff = String::from_utf8_lossy(&output.stdout).to_string();

        // Revert everything
        self.revert_to_baseline().await?;

        debug!("Captured diff ({} bytes)", diff.len());
        Ok(diff)
    }

    /// Apply a unified diff to the working tree.
    pub async fn apply_diff(&self, diff: &str) -> Result<()> {
        if diff.is_empty() {
            return Ok(());
        }

        let tmp = tempfile::NamedTempFile::new().context("Failed to create temp file")?;
        tokio::fs::write(tmp.path(), diff).await?;

        let output = Command::new("git")
            .args(["apply", "--whitespace=nowarn"])
            .arg(tmp.path())
            .current_dir(&self.workdir)
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            // Try with 3-way merge as fallback
            let output2 = Command::new("git")
                .args(["apply", "--3way", "--whitespace=nowarn"])
                .arg(tmp.path())
                .current_dir(&self.workdir)
                .output()
                .await?;
            if !output2.status.success() {
                bail!(
                    "Failed to apply diff: {}\n{}",
                    stderr,
                    String::from_utf8_lossy(&output2.stderr)
                );
            }
        }

        debug!("Applied diff successfully");
        Ok(())
    }

    /// Revert working tree to baseline (discard all uncommitted changes).
    pub async fn revert_to_baseline(&self) -> Result<()> {
        // Reset staged changes
        let output = Command::new("git")
            .args(["reset", "HEAD", "--quiet"])
            .current_dir(&self.workdir)
            .output()
            .await?;
        if !output.status.success() {
            bail!(
                "git reset failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        // Discard unstaged changes
        let output = Command::new("git")
            .args(["checkout", "."])
            .current_dir(&self.workdir)
            .output()
            .await?;
        if !output.status.success() {
            bail!(
                "git checkout failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        // Remove untracked files
        let output = Command::new("git")
            .args(["clean", "-fd", "--quiet"])
            .current_dir(&self.workdir)
            .output()
            .await?;
        if !output.status.success() {
            bail!(
                "git clean failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        debug!("Reverted to baseline");
        Ok(())
    }

    /// Capture the current diff from HEAD without reverting.
    /// Returns the unified diff string.
    pub async fn capture_diff(&self) -> Result<String> {
        // Stage everything to capture new files too
        Command::new("git")
            .args(["add", "-A"])
            .current_dir(&self.workdir)
            .output()
            .await?;

        // Get diff of staged changes
        let output = Command::new("git")
            .args(["diff", "--cached"])
            .current_dir(&self.workdir)
            .output()
            .await?;
        let diff = String::from_utf8_lossy(&output.stdout).to_string();

        // Unstage (but keep working tree changes)
        Command::new("git")
            .args(["reset", "HEAD", "--quiet"])
            .current_dir(&self.workdir)
            .output()
            .await?;

        debug!("Captured diff ({} bytes)", diff.len());
        Ok(diff)
    }

    /// Commit all current changes with the given message.
    /// Returns the commit hash.
    pub async fn commit_changes(&self, message: &str) -> Result<String> {
        Command::new("git")
            .args(["add", "-A"])
            .current_dir(&self.workdir)
            .output()
            .await?;

        let output = Command::new("git")
            .args(["commit", "-m", message])
            .current_dir(&self.workdir)
            .output()
            .await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("git commit failed: {}", stderr);
        }

        self.head_commit().await
    }

    /// Get the current HEAD commit hash.
    pub async fn head_commit(&self) -> Result<String> {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.workdir)
            .output()
            .await?;
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Get the current branch name.
    pub async fn current_branch(&self) -> Result<String> {
        let output = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(&self.workdir)
            .output()
            .await?;
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Revert working tree to baseline and check out the original branch.
    /// Used for cleanup on exit (normal or Ctrl+C).
    pub async fn restore_original_branch(&self) -> Result<()> {
        // Clean working tree first
        if let Err(e) = self.revert_to_baseline().await {
            debug!("revert_to_baseline during cleanup: {}", e);
        }

        if let Some(ref branch) = self.original_branch {
            let output = Command::new("git")
                .args(["checkout", branch])
                .current_dir(&self.workdir)
                .output()
                .await
                .context("Failed to run git checkout for original branch")?;

            if output.status.success() {
                info!("Restored original branch: {}", branch);
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                bail!("Failed to restore original branch '{}': {}", branch, stderr);
            }
        } else {
            info!("No original branch to restore (was detached HEAD)");
        }

        Ok(())
    }

    /// Parse file paths from a unified diff.
    pub fn files_in_diff(diff: &str) -> Vec<String> {
        let mut files = Vec::new();
        for line in diff.lines() {
            if let Some(path) = line.strip_prefix("+++ b/") {
                if path != "/dev/null" {
                    files.push(path.to_string());
                }
            }
        }
        files.sort();
        files.dedup();
        files
    }

    /// Compute SHA256 hashes for a set of files relative to workdir.
    pub async fn hash_files(workdir: &Path, files: &[String]) -> Result<HashMap<String, String>> {
        let mut hashes = HashMap::new();
        for file in files {
            let path = workdir.join(file);
            if path.exists() {
                let content = tokio::fs::read(&path).await?;
                let mut hasher = Sha256::new();
                hasher.update(&content);
                hashes.insert(file.clone(), hex::encode(hasher.finalize()));
            }
        }
        Ok(hashes)
    }
}
