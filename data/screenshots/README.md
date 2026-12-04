Os fixtures exigem perfil XDG e display isolados. Dentro do SDK/Flatpak definido
no manifesto, com sua extensão Rust disponível:

```sh
ui_profile=$(mktemp -d /tmp/drivesync-ui-test-XXXXXX)
export XDG_DATA_HOME="$ui_profile/data"
export XDG_CONFIG_HOME="$ui_profile/config"
export XDG_CACHE_HOME="$ui_profile/cache"
mkdir -p "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"
export DRIVESYNC_UI_PREVIEW_DIR=/caminho/absoluto/para/capturas
export GTK_A11Y=none GDK_BACKEND=broadway BROADWAY_DISPLAY=:17 GSK_RENDERER=cairo
gtk4-broadwayd :17 >"$ui_profile/broadway.log" 2>&1 &
broadway_pid=$!
trap 'kill "$broadway_pid"' EXIT
dbus-run-session -- cargo test -p drivesync --bin drivesync \
  account_only_layout_and_initial_name_editor -- --ignored --test-threads=1
```

O diretório de saída deve estar acessível ao Flatpak.
Use fixtures isolados; capturas não comprovam integração real com provedores ou portais.
