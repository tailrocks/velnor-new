// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::MisePlatform;
use crate::Os;

#[test]
fn a_moved_linux_x64_job_needs_a_pool_that_names_x64_or_declares_linux() {
    let rows = [
        ("ubuntu-x64-pool", None, true),
        ("linux-amd64", None, true),
        ("ubuntu-26.04-scale-set", Some(Os::Linux), true),
        ("ubuntu-26.04-scale-set", None, true),
        ("ubuntu-26.04-arm-scale-set", None, false),
        ("ubuntu-26.04-arm-scale-set", Some(Os::Linux), false),
        ("ubuntu-26.04-s390x", None, false),
        ("linux-pool", None, false),
        ("ubuntu-x86-pool", None, false),
        ("ubuntu-ampere-pool", None, false),
        ("linux-mips64", None, false),
        ("linux-x86", None, false),
        ("ubuntu-m1", None, false),
        ("velnor-box", None, false),
        ("velnor-box", Some(Os::Macos), false),
        ("velnor-box", Some(Os::Windows), false),
        ("ubuntu-x64-pool", Some(Os::Macos), false),
        ("linux-x64-pool", None, true),
        ("velnor-linux-amd64", None, true),
        ("x86_64-ubuntu-pool", None, true),
        ("linux-x86-64", None, true),
        ("velnor-box", Some(Os::Linux), true),
        ("ubuntu-x64-arm64-pool", None, false),
        ("ubuntu-x64-arm64-pool", Some(Os::Linux), false),
        ("ubuntu-x64-s390x-pool", None, false),
        ("darwin-amd64-notubuntu", None, false),
        ("darwin-amd64-notubuntu", Some(Os::Linux), false),
        ("ubuntu-26.04", None, true),
        ("ubuntu-slim", None, true),
        ("ubuntu-26.04-arm", None, false),
        ("macos-15", None, false),
        ("ubuntu-26.04-x64-farm", None, false),
        ("ubuntu-26.04-x64-farm", Some(Os::Linux), false),
        ("ubuntu-x64-xarm64", None, false),
        ("ubuntu-x64-graviton", None, false),
        ("ubuntu-x64-armory", None, false),
        ("ubuntu-x64-armv7l-pool", None, false),
        ("ubuntu-x64-armv7l-pool", Some(Os::Linux), false),
        ("ubuntu-x64-riscv-pool", None, false),
        ("ubuntu-x64-riscv-pool", Some(Os::Linux), false),
        ("ubuntu-x64-ppc-pool", Some(Os::Linux), false),
        ("ubuntu-x64-i586-pool", None, false),
        ("ubuntu-x64-s390-pool", None, false),
        ("ubuntu-x64-sparc-pool", Some(Os::Linux), false),
        ("ubuntu-x64-freebsd-pool", None, false),
        ("ubuntu-x64-power9-pool", None, false),
        ("ubuntu-x64-win11-pool", None, false),
        ("ubuntu-x64-mac14-pool", None, false),
        ("ubuntu-x64-windows2025", None, false),
        ("ubuntu-x64-windows2025", Some(Os::Linux), false),
        ("ubuntu-x64-machine-pool", None, false),
        ("ubuntu-x64-winter-pool", None, false),
        ("ubuntu-x64-winbox", None, false),
        ("ubuntu-x64-m2pro", None, false),
        ("ubuntu-x64-m7g", None, false),
        ("ubuntu-x64-m.2", None, false),
        ("ubuntu-x64-m_2", None, false),
        ("ubuntu-x64-altra", None, false),
        ("ubuntu-x64-cobalt", None, false),
        ("ubuntu-x64-apple", None, false),
        ("ubuntu-x64-rpi", None, false),
        ("ubuntu-x64-raspberry", None, false),
        ("ubuntu-x64-macpro", None, false),
        ("ubuntu-x64-darwin", None, false),
        ("ubuntu-x64-big-pool", None, true),
        ("ubuntu-x64-solaris", None, false),
        ("ubuntu-x64-solaris", Some(Os::Linux), false),
        ("ubuntu-x64-illumos", None, false),
        ("ubuntu-x64-aix", None, false),
        ("ubuntu-x64-aix7", None, false),
        ("ubuntu-x64-hpux", None, false),
        ("ubuntu-x64-ios", None, false),
        ("ubuntu-x64-ios17", None, false),
        ("ubuntu-x64-android", None, false),
        ("ubuntu-x64-cygwin", None, false),
        ("ubuntu-x64-macbook", None, false),
        ("ubuntu-macbook-pool", Some(Os::Linux), false),
        ("ubuntu-x64-winserver", None, false),
        ("ubuntu-winnt-pool", None, false),
        ("ubuntu-x64-ia64", None, false),
        ("ubuntu-x64-windows2022", None, false),
        ("ubuntu-x64-macos14", None, false),
        ("ubuntu-x64-arm64v8", None, false),
        ("ubuntu-x64-apple-silicon", None, false),
        ("ubuntu-x64-iosevka-pool", None, true),
        ("ubuntu-x64-aixle-pool", None, true),
    ];
    for (label, declared_os, accepted) in rows {
        assert_eq!(
            MisePlatform::is_linux_x64_pool(label, declared_os),
            accepted,
            "{label} {declared_os:?}"
        );
    }
}

#[test]
fn arm_is_a_substring_for_the_runner_and_the_linux_x64_predicate() {
    let rows = [
        ("ubuntu-26.04-x64-farm", "arm64"),
        ("ubuntu-x64-xarm64", "arm64"),
        ("ubuntu-26.04-arm-scale-set", "arm64"),
        ("ubuntu-x64-armv7l-pool", "arm64"),
        ("linux-aarch64-pool", "arm64"),
    ];
    for (label, arch) in rows {
        assert_eq!(
            MisePlatform::runner(label),
            Some(MisePlatform::new("linux", arch)),
            "{label}"
        );
        assert_eq!(
            MisePlatform::is_linux_x64_pool(label, None),
            arch == "x64",
            "{label}"
        );
    }
}

#[test]
fn the_runner_platform_and_the_pool_rule_read_a_label_by_the_same_words() {
    let rows = [
        ("ubuntu-26.04-x64-farm", Some("linux-arm64"), false),
        ("ubuntu-26.04-scale-set", Some("linux-x64"), true),
        ("ubuntu-x64-armv7l-pool", Some("linux-arm64"), false),
        ("ubuntu-26.04-arm", Some("linux-arm64"), false),
        ("linux-aarch64-pool", Some("linux-arm64"), false),
        ("windows-11-arm", Some("windows-arm64"), false),
        ("macos-15-x86_64", Some("macos-x64"), false),
        ("velnor-box", None, true),
        ("ubuntu-x64-s390x-pool", None, false),
        ("linux-ppc64le", None, false),
        ("ubuntu-riscv64", None, false),
        ("linux-mips64", None, false),
        ("ubuntu-x64-macos-pool", None, false),
        ("macos-15-s390x", None, false),
        ("windows-x64-ppc-pool", None, false),
        ("ubuntu-x64-freebsd-pool", None, false),
    ];
    for (label, platform, accepted) in rows {
        assert_eq!(
            MisePlatform::runner(label).map(MisePlatform::lock_key),
            platform.map(str::to_owned),
            "{label}"
        );
        assert_eq!(
            MisePlatform::is_linux_x64_pool(label, Some(Os::Linux)),
            accepted,
            "{label}"
        );
    }
}
#[test]
fn a_label_outside_the_label_alphabet_is_never_a_linux_x64_pool() {
    for label in [
        "ubuntu-x64-pool/arm64",
        "ubuntu-x64-pool:arm64",
        "ubuntu-x64-pool arm64",
        "ubuntu-${{ matrix.arch }}-x64",
        "ubuntu-x64-pool\u{2011}arm64",
        "ubuntu-x64-pool-\u{430}rm64",
        "ubuntu-x64-pool\n",
        "",
    ] {
        for declared_os in [None, Some(Os::Linux)] {
            assert!(
                !MisePlatform::is_linux_x64_pool(label, declared_os),
                "{label:?} {declared_os:?}"
            );
        }
    }
}

#[test]
fn an_apple_silicon_word_names_macos_arm64_and_is_no_linux_x64_pool() {
    let rows = [
        ("macos-m1-pool", Some("macos-arm64")),
        ("macos-m2", Some("macos-arm64")),
        ("macos-apple-silicon", Some("macos-arm64")),
        ("macos-m1-x64", Some("macos-x64")),
        ("ubuntu-26.04-m5-large", Some("linux-x64")),
        ("ubuntu-m1-pool", Some("linux-x64")),
        ("ubuntu-apple-pool", Some("linux-x64")),
        ("windows-m1-pool", Some("windows-x64")),
    ];
    for (label, platform) in rows {
        assert_eq!(
            MisePlatform::runner(label).map(MisePlatform::lock_key),
            platform.map(str::to_owned),
            "{label}"
        );
    }
    for label in [
        "ubuntu-26.04-m5-large",
        "ubuntu-m1-pool",
        "ubuntu-x64-m2pro",
        "ubuntu-x64-apple",
    ] {
        assert!(!MisePlatform::is_linux_x64_pool(label, None), "{label}");
    }
}

#[test]
fn an_arm_cpu_family_names_linux_arm64_and_a_32_bit_x86_word_names_no_platform() {
    let rows = [
        ("linux-arm64-graviton", Some("linux-arm64")),
        ("ubuntu-graviton-pool", Some("linux-arm64")),
        ("ubuntu-ampere-pool", Some("linux-arm64")),
        ("ubuntu-x64-altra", Some("linux-arm64")),
        ("ubuntu-cobalt", Some("linux-arm64")),
        ("ubuntu-rpi5", Some("linux-arm64")),
        ("ubuntu-raspberry", Some("linux-arm64")),
        ("ubuntu-x86-pool", None),
        ("linux-x86-pool", None),
        ("ubuntu-x86-64-pool", Some("linux-x64")),
        ("ubuntu-x86_64-pool", Some("linux-x64")),
        ("ubuntu-x86-64-x86", None),
        ("linux-x86-64-x86", None),
        ("ubuntu-x86-64-x86-64", Some("linux-x64")),
    ];
    for (label, platform) in rows {
        assert_eq!(
            MisePlatform::runner(label).map(MisePlatform::lock_key),
            platform.map(str::to_owned),
            "{label}"
        );
        assert_eq!(
            MisePlatform::is_linux_x64_pool(label, None),
            platform == Some("linux-x64"),
            "{label}"
        );
        assert!(
            !MisePlatform::is_linux_x64_pool(label, Some(Os::Linux))
                || platform == Some("linux-x64"),
            "{label}"
        );
    }
}
