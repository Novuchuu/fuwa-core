# home-manager module: periodic fuwa-syncd via systemd user timer.
{ config, lib, ... }:
let
  cfg = config.programs.fuwa.backgroundSync;
  slug =
    let
      clean = lib.filter (c: (builtins.match "[a-zA-Z0-9-]" (toString c)) != null) (lib.stringToCharacters cfg.appId);
    in
      lib.substring 0 40 (lib.concatStrings clean);
  unitName = "fuwa-syncd-" + (if slug == "" then "app" else slug);
in
{
  options.programs.fuwa.backgroundSync = {
    enable = lib.mkEnableOption "Fuwa quiet background sync (systemd user timer for fuwa-syncd)";
    package = lib.mkOption {
      type = lib.types.package;
      description = "fuwa-syncd binary built for this Fuwa app (one pass per timer tick).";
    };
    appId = lib.mkOption {
      type = lib.types.str;
      example = "fuwa-focus";
      description = "App slug passed to systemd unit descriptions (same as fuwa_core::app().slug).";
    };
    interval = lib.mkOption {
      type = lib.types.str;
      default = "30min";
      example = "30min";
      description = "systemd timer OnUnitActiveSec value between passes.";
    };
  };

  config = lib.mkIf cfg.enable {
    systemd.user.services.${unitName} = {
      Unit.Description = "Fuwa quiet sync (${cfg.appId})";
      Service = {
        Type = "oneshot";
        ExecStart = lib.getExe cfg.package;
      };
    };
    systemd.user.timers.${unitName} = {
      Unit.Description = "Schedule Fuwa quiet sync (${cfg.appId})";
      Timer = {
        Unit = "${unitName}.service";
        OnBootSec = "5min";
        OnUnitActiveSec = cfg.interval;
        Persistent = true;
      };
      Install.WantedBy = [ "timers.target" ];
    };
  };
}