cask "sync-safe-vault" do
  version "0.5.0"

  on_arm do
    sha256 :no_check # Replace with SHA-256 from v0.3.0 SHA256SUMS.txt at release cut
    url "https://github.com/qjx12388/sync-safe-vault/releases/download/v#{version}/SyncSafeVault-#{version}-arm64.dmg"
  end

  on_intel do
    sha256 :no_check # Replace with SHA-256 from v0.3.0 SHA256SUMS.txt at release cut
    url "https://github.com/qjx12388/sync-safe-vault/releases/download/v#{version}/SyncSafeVault-#{version}-x86_64.dmg"
  end

  name "SyncSafeVault"
  desc "Local-only sync health monitor, rolling FastCDC snapshots, and bulk Trash restorer"
  homepage "https://github.com/qjx12388/sync-safe-vault"

  depends_on macos: ">= :ventura"

  app "SyncSafeVault.app"
  binary "#{appdir}/SyncSafeVault.app/Contents/MacOS/ssv"

  uninstall quit: "dev.syncsafevault.app"

  zap trash: [
    "~/Library/Application Support/SyncSafeVault",
    "~/Library/Preferences/dev.syncsafevault.app.plist",
  ]
end
