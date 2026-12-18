cask "seamora-key" do
  arch arm: "arm64", intel: "x86_64"

  version "2026.12.18"
  sha256 arm:   "1d01711f96b6a5d8c6b38a3cb73be105893835eb8984eaabcd439e085e1fdab6",
         intel: "bca04d7a0e3625426f8356c0c5af998cb31d13bed5948acad56ab4dde9908f0d"

  url "https://github.com/seamora-app/seamora-key/releases/download/v#{version}/seamora-key-#{version}-macos-#{arch}.dmg"
  name "Seamora Key"
  name "CacCac"
  desc "Lightweight, fast Vietnamese typing engine and text encoding converter in Rust"
  homepage "https://seamora.app"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :monterey"

  app "seamora-key.app"

  uninstall quit:      "vn.key.seamora.app",
            launchctl: "vn.key.seamora.app"

  zap trash: [
    "~/Library/Application Support/seamora-key",
    "~/Library/LaunchAgents/vn.key.seamora.app.plist",
  ]
end
