# A NixOS machine to build, run and test Plays on Linux from a Mac, over
# SSH: the flake's dev shell for building, rustup for Rust, the GPU's
# Vulkan and VA-API drivers, and what the tests run (the ffmpeg CLI, zsh).
# Reached as HOSTNAME.local. The machine's own configuration imports it and
# says who works on it, with what key:
#
#   imports = [ /home/me/plays/nix/dev-machine.nix ];
#   plays.devMachine = {
#     user = "me";
#     authorizedKeys = [ "ssh-ed25519 AAAA… plays-vm" ];
#     utm = true;
#   };
#
# An Intel or AMD GPU's VA-API driver is the machine's to add
# (hardware.graphics.extraPackages: intel-media-driver; AMD's is in Mesa).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.plays.devMachine;
in
{
  options.plays.devMachine = {
    user = lib.mkOption {
      type = lib.types.str;
      description = "Who works on the machine, over SSH, with sudo.";
    };
    authorizedKeys = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "The public keys that log in as `user`.";
    };
    utm = lib.mkEnableOption "a UTM (QEMU) guest's clipboard and agent";
  };

  config = {
    nix.settings = {
      experimental-features = [
        "nix-command"
        "flakes"
      ];
      trusted-users = [ cfg.user ];
      auto-optimise-store = true;
    };
    nix.gc = {
      automatic = true;
      options = "--delete-older-than 14d";
    };

    users.users.${cfg.user} = {
      isNormalUser = true;
      extraGroups = [
        "wheel"
        "video"
        "render"
        "audio"
      ];
      openssh.authorizedKeys.keys = cfg.authorizedKeys;
    };
    # Builds and tests run over SSH with no one to type a password.
    security.sudo.wheelNeedsPassword = false;

    services.openssh = {
      enable = true;
      settings = {
        PasswordAuthentication = false;
        KbdInteractiveAuthentication = false;
        PermitRootLogin = "no";
      };
    };
    # HOSTNAME.local from the Mac.
    services.avahi = {
      enable = true;
      nssmdns4 = true;
      publish = {
        enable = true;
        addresses = true;
      };
    };

    # Mesa's Vulkan and VA-API drivers, in /run/opengl-driver: Venus and
    # virgl in a VM, the GPU's own on a machine.
    hardware.graphics.enable = true;

    # Room to link Plays where memory is short.
    zramSwap.enable = true;

    environment.systemPackages = with pkgs; [
      git
      rustup
      python3
      ffmpeg
      zsh
      vulkan-tools
      libva-utils
      mesa-demos
      pciutils
      ripgrep
      jq
      tmux
      htop
    ];

    # A release's plays, as downloaded, finds its libraries.
    programs.nix-ld = {
      enable = true;
      libraries = with pkgs; [
        alsa-lib
        fontconfig
        freetype
        libGL
        libva
        libvdpau
        libx11
        libxcb
        libxcursor
        libxi
        libxkbcommon
        openssl
        vulkan-loader
        wayland
        zlib
        zstd
      ];
    };

    # UTM's shared clipboard: SPICE's daemon, and its agent in each desktop
    # session, which carries the clipboard. A GNOME session skips the agent's
    # autostart entry (X-systemd-skip), so it starts with the session here,
    # reaching a Wayland desktop through XWayland. Desktops that run
    # autostart entries themselves, as XFCE does, would start a second agent,
    # and the daemon turns off a session's agents when it has two, so the
    # entry is hidden: /etc/xdg comes first in XDG_CONFIG_DIRS.
    services.spice-vdagentd.enable = lib.mkIf cfg.utm true;
    environment.etc."xdg/autostart/spice-vdagent.desktop" = lib.mkIf cfg.utm {
      text = ''
        [Desktop Entry]
        Type=Application
        Name=Spice vdagent
        Hidden=true
      '';
    };
    systemd.user.services.spice-vdagent = lib.mkIf cfg.utm {
      description = "SPICE agent, sharing the clipboard with UTM";
      wantedBy = [ "graphical-session.target" ];
      partOf = [ "graphical-session.target" ];
      after = [ "graphical-session.target" ];
      serviceConfig = {
        ExecStart = "${pkgs.spice-vdagent}/bin/spice-vdagent -x";
        Restart = "on-failure";
        RestartSec = 2;
      };
    };
    services.qemuGuest.enable = lib.mkIf cfg.utm true;
  };
}
