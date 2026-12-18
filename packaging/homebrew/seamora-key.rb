cask "seamora-key" do
  version "2026.12.16"
  sha256 :no_check # Replace with SHA-256 from seamora-key-#{version}-universal.dmg.sha256 on release

  url "https://seamora.app/releases/v#{version}/seamora-key-#{version}-universal.dmg"
  name "Seamora Key"
  name "CacCac"
  desc "Lightweight, fast Vietnamese typing engine and text encoding converter in Rust"
  homepage "https://seamora.app"

  livecheck do
    url "https://seamora.app/releases"
    regex(/seamora-key[._-]v?(\d+(?:\.\d+)+)-universal\.dmg/i)
  end

  depends_on macos: ">= :ventura"

  app "seamora-key.app"

  uninstall quit:      "vn.key.seamora.app",
            launchctl: "vn.key.seamora.app"

  zap trash: [
    "~/Library/Application Support/seamora-key",
    "~/Library/LaunchAgents/vn.key.seamora.app.plist",
  ]
end
