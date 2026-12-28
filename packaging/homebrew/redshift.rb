# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

# scripts/release.sh fills in the version and the SHA-256, and writes what goes into the tap to
# target/dist/redshift.rb (docs/RELEASING.md).
cask "redshift" do
  version "0.1.0"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/ria3100/redshift/releases/download/v#{version}/Redshift-#{version}.dmg"
  name "Redshift"
  desc "Agentic Development Environment"
  homepage "https://github.com/ria3100/redshift"

  # Redshift updates itself.
  auto_updates true
  depends_on arch: :arm64
  depends_on macos: :tahoe

  app "Redshift.app"

  # ~/.redshift stays: it holds the user's bots and worktrees with work in them.
  zap trash: [
    "~/Library/Application Support/redshift",
    "~/Library/Caches/io.github.ria3100.redshift",
    "~/Library/Preferences/io.github.ria3100.redshift.plist",
  ]
end
