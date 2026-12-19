# Homebrew formula for Begira on Linux (BEG-160).
#
# Tap update process:
#   When promoting a verified GitHub Release tag (e.g. v0.1.0), copy the exact
#   digests from the published release's `SHA256SUMS` file into the `sha256`
#   fields below for `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`.
#   Do NOT commit local staging digests as published release digests.
class Begira < Formula
  desc "Local, read-only supervision companion for terminal, browser, and agent sessions"
  homepage "https://github.com/Rubentxu/begira"
  version "0.1.0"
  license "MIT"

  on_linux do
    on_intel do
      url "https://github.com/Rubentxu/begira/releases/download/v#{version}/begira-#{version}-x86_64-unknown-linux-gnu.tar.gz"
      # Replace with digest from published GitHub Release SHA256SUMS.
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end

    on_arm do
      url "https://github.com/Rubentxu/begira/releases/download/v#{version}/begira-#{version}-aarch64-unknown-linux-gnu.tar.gz"
      # Replace with digest from published GitHub Release SHA256SUMS.
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  def install
    bin.install "begira"
    ext_zip = "begira-extension-#{version}.zip"
    pkgshare.install ext_zip if File.exist?(ext_zip)
  end

  def caveats
    <<~EOS
      Run `begira doctor` to check host capabilities or `begira setup` to
      configure browser native messaging and MCP integrations.

      The companion browser extension archive (when included) is installed in:
        #{pkgshare}/begira-extension-#{version}.zip
    EOS
  end

  test do
    assert_equal "begira #{version}", shell_output("#{bin}/begira --version").strip
  end
end
