#!/bin/sh
# Installs @PACKAGE@ @VERSION@ for @TARGET@. Run it with: sh @INSTALLER@
# As root, it installs into /usr/local. As another user, it installs into ~/.local, when
# ~/.local/bin is on PATH, as it is in a login shell on Azure Linux. Then it offers to point
# Azure's host names at Azure Double on this machine, as 'azure-double hosts apply' does.
# Run it with --help for the options.
set -eu
if [ ! -f "$0" ] || [ ! -r "$0" ]; then
  echo "@PACKAGE@: run this installer as: sh <file>" >&2
  exit 1
fi
usage="Usage: sh @INSTALLER@ [--name-resolution yes|no] [--uninstall]"
refuse() {
  printf '%s\n' "@PACKAGE@: $1, so nothing changed." "$usage" >&2
  exit 2
}
answer=
uninstall=
while [ $# -gt 0 ]; do
  case "$1" in
    --name-resolution)
      [ -z "$answer" ] || refuse "--name-resolution is given more than once"
      [ $# -ge 2 ] || refuse "--name-resolution needs yes or no after it"
      case "$2" in
        yes | no) answer=$2 ;;
        *) refuse "--name-resolution needs yes or no after it, not '$2'" ;;
      esac
      shift 2
      ;;
    --uninstall)
      uninstall=1
      shift
      ;;
    -h | --help)
      cat <<EOF
$usage

Installs @PACKAGE@ @VERSION@: as the root user into /usr/local, and as another user into
~/.local, which needs ~/.local/bin on PATH.

Released Azure clients have Azure's host names built in, such as graph.microsoft.com. After
installing, the installer offers to make those names reach Azure Double on this machine, with
the change 'azure-double hosts apply' makes: it adds entries for them to /etc/hosts and lets
azure-double listen on port 443. Until the change is undone, the real Azure endpoints at those
names are unreachable from this machine. On a terminal, the installer shows the change and
asks, or says why there's nothing to add. Otherwise, it doesn't make the change.

Options:
  --name-resolution yes  Make the change without asking. Needs the root user or sudo.
  --name-resolution no   Don't make the change, and don't ask.
  --uninstall            Undo the change, which leaves /etc/hosts as it was before it, and
                         remove the installed files.
  -h, --help             Show this help.
EOF
      exit 0
      ;;
    *) refuse "'$1' isn't an option" ;;
  esac
done
[ -z "$uninstall" ] || [ -z "$answer" ] || refuse "--uninstall takes no other option"
incomplete() {
  echo "@PACKAGE@: $0 is incomplete, so nothing was installed." >&2
  exit 1
}
# Quotes $1 for a shell, as azure-double prints a path.
quote() {
  q="'"
  rest=$1
  quoted=
  while :; do
    case "$rest" in
      *"$q"*)
        quoted="$quoted${rest%%"$q"*}'\''"
        rest=${rest#*"$q"}
        ;;
      *)
        printf "'%s'" "$quoted$rest"
        return
        ;;
    esac
  done
}
if [ "$(id -u)" -eq 0 ]; then
  prefix=/usr/local
  sudo=
  program=@PACKAGE@
else
  prefix="${HOME:?HOME is not set}/.local"
  sudo=sudo
fi
bin="$prefix/bin/@PACKAGE@"
[ -z "$sudo" ] || program=$(quote "$bin")
if [ -n "$sudo" ] && ! command -v sudo >/dev/null 2>&1; then
  sudo=none
fi
if [ "$sudo" = sudo ]; then
  apply="sudo $program hosts apply"
  remove="sudo $program hosts remove"
else
  apply="$program hosts apply"
  remove="$program hosts remove"
fi
if [ "$sudo" = none ]; then
  later="To point Azure's host names at Azure Double later, run as the root user: $apply"
else
  later="To point Azure's host names at Azure Double later, run: $apply"
fi
cannot="sudo isn't installed and this installer isn't running as the root user"
if [ -n "$uninstall" ]; then
  found=
  for file in @INSTALLED@; do
    [ ! -e "$file" ] || found=1
  done
  if [ -z "$found" ]; then
    echo "@PACKAGE@ is not installed in $prefix, so there is nothing to remove."
    exit 0
  fi
  # The block in /etc/hosts and the port permission come out first, so a failure leaves the CLI
  # to run the command with.
  if [ -e "$bin" ]; then
    if [ -z "$sudo" ]; then
      removed=yes
      "$bin" hosts remove || removed=
    elif out=$("$bin" hosts remove 2>&1); then
      removed=yes
      [ -z "$out" ] || printf '%s\n' "$out"
    elif [ "$sudo" = sudo ]; then
      removed=yes
      sudo "$bin" hosts remove || removed=
    else
      printf '%s\n' "$out" "@PACKAGE@: $cannot, so it can't undo the change to /etc/hosts, and nothing was removed. As the root user, run: $remove" "Then run this installer with --uninstall again." >&2
      exit 1
    fi
    if [ -z "$removed" ]; then
      echo "@PACKAGE@: the change to /etc/hosts couldn't be undone, for the reason above, so nothing was removed." >&2
      exit 1
    fi
  fi
  rm -f @INSTALLED@
  rmdir "$prefix/share/doc/@PACKAGE@" 2>/dev/null || true
  echo "Removed @PACKAGE@ from $prefix."
  exit 0
fi
case ":$PATH:" in
  *":$prefix/bin:"*) ;;
  *)
    echo "@PACKAGE@: $prefix/bin is not on PATH, so nothing was installed." >&2
    echo "Add $prefix/bin to PATH and run this installer again, or run it as root to install into /usr/local/bin." >&2
    exit 1
    ;;
esac
mkdir -p "$prefix/bin" "$prefix/share/doc/@PACKAGE@"
trap 'rm -f @STAGING@' EXIT
@COPIES@
@MOVES@
echo "Installed @PACKAGE@ @VERSION@ in $bin."
if [ -z "$answer" ]; then
  answer=no
  if [ -t 0 ] && [ "$sudo" != none ]; then
    if ! plan=$("$bin" hosts show 2>&1); then
      echo
      printf '%s\n' "$plan" >&2
      printf '%s\n' "@PACKAGE@ is installed and works. The installer made no other change." "$later"
      exit 0
    fi
    # The plan's last line says whether apply would change anything. Without a question, the
    # installer still prints the plan's warnings about lines outside the block.
    nl='
'
    lines() {
      printf '%s\n' "$plan" | while IFS= read -r line; do
        case "$line" in
          "$1"*) printf '%s\n' "$line" ;;
        esac
      done
    }
    warnings() {
      lines 'Warning: ' >&2
    }
    case "${plan##*"$nl"}" in
      'This only shows the change.'*)
        plan=${plan%"$nl"*}
        # A plan that adds nothing only takes out entries that the running instance doesn't
        # use, which isn't what the question offers.
        case "$nl$plan" in
          *"$nl+ "*) ;;
          *)
            warnings
            echo "Name resolution needs nothing added for the Azure Double running now, so the installer leaves /etc/hosts as it is. That Azure Double doesn't use these entries, and '@PACKAGE@ hosts apply' would take them out while it runs:"
            lines '- '
            printf '%s\n' "To undo the setup, run: $remove"
            exit 0
            ;;
        esac
        ;;
      'The hosts file has these entries already.'*)
        warnings
        printf '%s\n' "Name resolution is already set up: /etc/hosts has the entries Azure Double needs, and '@PACKAGE@ hosts apply' would change nothing." "To undo it, run: $remove"
        exit 0
        ;;
      *)
        warnings
        printf '%s\n' "${plan##*"$nl"}" "$later"
        exit 0
        ;;
    esac
    echo
    echo "Released Azure clients have Azure's host names built in, such as graph.microsoft.com. To make those names reach Azure Double on this machine, the installer can add entries for them to /etc/hosts, the file the system reads before it asks a DNS server, and let @PACKAGE@ listen on port 443, where the clients send them. This is the change, as '@PACKAGE@ hosts show' prints it:"
    printf '%s\n' "$plan"
    echo
    printf '%s\n' "After this change, the real Azure endpoints at these names are unreachable from this machine until you undo it. To undo it, run: $remove" "Uninstalling with 'sh @INSTALLER@ --uninstall' undoes it too."
    if [ -z "$sudo" ]; then
      printf 'Make this change now? [y/N] '
    else
      printf 'Make this change now? sudo may ask for your password. [y/N] '
    fi
    reply=
    read -r reply || true
    case "$reply" in
      [Yy] | [Yy][Ee][Ss]) answer=yes ;;
    esac
  fi
fi
if [ "$answer" = no ]; then
  printf '%s\n' "$later"
  exit 0
fi
if [ "$sudo" = none ]; then
  printf '%s\n' "@PACKAGE@: $cannot, so it can't point Azure's host names at Azure Double. @PACKAGE@ is installed and works. As the root user, run: $apply" >&2
  exit 1
fi
# The person answered already, or passed --name-resolution yes, so apply doesn't ask again.
if $sudo "$bin" hosts apply --yes; then
  printf '%s\n' "To undo this, run: $remove"
  exit 0
fi
printf '%s\n' "@PACKAGE@ is installed and works, but the installer couldn't make the whole change, for the reason above." "If any part of the change was made, undo it with: $remove" "$later" >&2
exit 1
