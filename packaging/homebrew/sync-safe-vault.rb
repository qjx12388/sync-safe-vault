# Homebrew cask for qjx12388/sync-safe-vault (canonical copy lives in qjx12388/homebrew-tap).
cask "sync-safe-vault" do
  version "1.1.0"

  on_arm do
    sha256 "3c16c154994f5b1a4744ef23b0e096d0aac21b0f0477a99d4d9d2724b7c11e22"
    url "https://github.com/qjx12388/sync-safe-vault/releases/download/v#{version}/SyncSafeVault-#{version}-arm64.dmg"
  end

  on_intel do
    sha256 "3ed57285cd876c6e5393d15e5d01068440b5c0406a95ad127712f71470f58abf"
    url "https://github.com/qjx12388/sync-safe-vault/releases/download/v#{version}/SyncSafeVault-#{version}-x86_64.dmg"
  end

  name "SyncSafeVault"
  desc "Local-only sync health monitor, rolling FastCDC snapshots, and bulk Trash restorer"
  homepage "https://qjx12388.github.io/sync-safe-vault/"

  depends_on macos: ">= :ventura"

  app "SyncSafeVault.app"
  binary "#{appdir}/SyncSafeVault.app/Contents/MacOS/ssv"

  uninstall quit: "dev.syncsafevault.app"

  zap trash: [
    "~/Library/Application Support/SyncSafeVault",
    "~/Library/Preferences/dev.syncsafevault.app.plist",
  ]
end
