# frozen_string_literal: true

# `just formula` writes the URLs and the sums after a release. The sums are zeros until the first one.
class Hiroen < Formula
  desc "Read-only terminal view of a git repository"
  homepage "https://github.com/mei28/hiroen"
  license "MIT"

  # hiroen needs git 2.45.1. The git in Apple's tools for macOS 15 is older, and so is that of some
  # Linux distributions.
  uses_from_macos "git", since: :tahoe

  on_macos do
    on_arm do
      url "https://github.com/mei28/hiroen/releases/download/v0.1.0/hiroen-0.1.0-aarch64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end

    on_intel do
      url "https://github.com/mei28/hiroen/releases/download/v0.1.0/hiroen-0.1.0-x86_64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/mei28/hiroen/releases/download/v0.1.0/hiroen-0.1.0-aarch64-unknown-linux-musl.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end

    on_intel do
      url "https://github.com/mei28/hiroen/releases/download/v0.1.0/hiroen-0.1.0-x86_64-unknown-linux-musl.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  def install
    bin.install "hiroen"
    # Homebrew itself keeps the LICENSE, but not a folder.
    prefix.install "licenses"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/hiroen --version")
  end
end
