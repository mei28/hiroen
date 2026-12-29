# frozen_string_literal: true

# `just formula` writes the URLs and the sums after a release.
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
      sha256 "e3f8c354b75868961af3f1ed61d98bdcb554e3de2b4ebc32d8d8b8e36858d9ae"
    end

    on_intel do
      url "https://github.com/mei28/hiroen/releases/download/v0.1.0/hiroen-0.1.0-x86_64-apple-darwin.tar.gz"
      sha256 "72e9c9d181f91c5650e026fae4f64738d2e4818c9f36cdef4e0da8ffb88e0c2f"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/mei28/hiroen/releases/download/v0.1.0/hiroen-0.1.0-aarch64-unknown-linux-musl.tar.gz"
      sha256 "00f2268a5bd0b2c25f6ccda0f2f6a23276a28864f5ae28fb8fd76b016038c4c9"
    end

    on_intel do
      url "https://github.com/mei28/hiroen/releases/download/v0.1.0/hiroen-0.1.0-x86_64-unknown-linux-musl.tar.gz"
      sha256 "a00b186c3372b6db0ca1f624ef765586f1f97644b7cbf431aa6cb8ff85efa31b"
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
