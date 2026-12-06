# shellcheck shell=sh
# Configure interactive askpass helper for desktop privilege prompts
if [ -x /usr/local/bin/linuxbox-askpass ]; then
    export SUDO_ASKPASS=/usr/local/bin/linuxbox-askpass
fi
