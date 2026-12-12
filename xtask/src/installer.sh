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

Installing replaces @PACKAGE@, which takes away the permission to listen on ports below 1024,
such as 443, that '@PACKAGE@ hosts apply' gave it. When the installed @PACKAGE@ has that
permission and the installer doesn't give it back, the installer keeps that @PACKAGE@ and says
how to upgrade.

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
# The permission to listen on ports below 1024 is on the program file, so installing, which
# replaces the file, takes it away. The installer reads it as azure-double does, with the first
# getcap in these directories, and gives it back only by running 'hosts apply'. When it doesn't,
# it keeps the program that has it. getcap reads a symbolic link itself, which never has the
# permission, while azure-double reads the file the link leads to, so where the program is a
# link, the installer reads that file.
held=
if [ -f "$bin" ]; then
  target=$bin
  [ ! -L "$bin" ] || target=$(readlink -f "$bin" 2>/dev/null) || target=$bin
  for getcap in /usr/sbin/getcap /usr/bin/getcap /sbin/getcap /bin/getcap; do
    [ -x "$getcap" ] || continue
    case "$("$getcap" "$target" 2>/dev/null || true)" in
      "$target cap_net_bind_service=ep" | "$target = cap_net_bind_service+ep") held=yes ;;
    esac
    break
  done
fi
# Where the installer sets aside the installed file $1, beside it. A rename keeps the file, and
# with it the permission.
previous() {
  printf '%s\n' "${1%/*}/.${1##*/}.previous.$$"
}
set_aside=
put_back() {
  for file in @INSTALLED@; do
    old=$(previous "$file")
    [ ! -e "$old" ] || mv -f "$old" "$file"
  done
  set_aside=
}
drop_previous() {
  for file in @INSTALLED@; do
    rm -f "$(previous "$file")"
  done
  set_aside=
}
# Exits with the program that has the permission in place, and says how to upgrade. $1, when
# given, says why the change wouldn't give the permission back.
kept() {
  if [ -n "$set_aside" ]; then
    put_back
    outcome="it put back the @PACKAGE@ that was installed before."
  else
    outcome="it installed nothing."
  fi
  {
    printf '%s\n' "@PACKAGE@: $bin has the permission to listen on ports below 1024 that '@PACKAGE@ hosts apply' gave it, and installing replaces that file, which takes the permission away. The installer gives the permission back only when it points Azure's host names at Azure Double, which it didn't, so $outcome"
    [ $# -eq 0 ] || printf '%s\n' "$1"
    if [ "$sudo" = none ]; then
      printf '%s\n' "To install @PACKAGE@ @VERSION@, first undo the change as the root user with: $remove" "Then run this installer again, and to point Azure's host names at Azure Double again, run as the root user: $apply"
    else
      printf '%s\n' "To install @PACKAGE@ @VERSION@ and give it the permission, run: sh @INSTALLER@ --name-resolution yes" "To install it without the permission, first undo the change with: $remove"
    fi
  } >&2
  exit 1
}
# Without a question or sudo, the installer can't give the permission back, so it installs
# nothing.
if [ -n "$held" ]; then
  case "$answer" in
    no) kept ;;
    '') { [ -t 0 ] && [ "$sudo" != none ]; } || kept ;;
  esac
  [ "$sudo" != none ] || kept
fi
mkdir -p "$prefix/bin" "$prefix/share/doc/@PACKAGE@"
trap 'rm -f @STAGING@; [ -z "$set_aside" ] || put_back' EXIT
trap 'exit 1' HUP INT TERM
@COPIES@
if [ -n "$held" ]; then
  set_aside=yes
  for file in @INSTALLED@; do
    [ ! -e "$file" ] || mv -f "$file" "$(previous "$file")"
  done
fi
@MOVES@
echo "Installed @PACKAGE@ @VERSION@ in $bin."
ask=
if [ -z "$answer" ]; then
  if [ -t 0 ] && [ "$sudo" != none ]; then
    ask=yes
  else
    answer=no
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
if ! plan=$("$bin" hosts show 2>&1); then
  [ -z "$ask" ] || echo
  printf '%s\n' "$plan" >&2
  [ -z "$set_aside" ] || kept
  if [ -n "$ask" ]; then
    printf '%s\n' "@PACKAGE@ is installed and works. The installer made no other change." "$later"
    exit 0
  fi
  printf '%s\n' "@PACKAGE@ is installed and works, but the installer couldn't point Azure's host names at Azure Double, for the reason above, and made no other change." "$later" >&2
  exit 1
fi
nl='
'
# The plan's last line says whether apply would change anything.
last=${plan##*"$nl"}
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
if [ -n "$set_aside" ]; then
  case "$nl$plan" in
    *"$nl+ cap_net_bind_service=ep "*) ;;
    *) kept "'@PACKAGE@ hosts apply' wouldn't give the new @PACKAGE@ the permission now, as when the Azure Double running now has no host name on a port below 1024, so stop that Azure Double before you install with --name-resolution yes." ;;
  esac
fi
case "$last" in
  'This only shows the change.'*)
    plan=${plan%"$nl"*}
    # A plan that adds nothing only takes out entries that the running instance doesn't use,
    # which isn't what the question or --name-resolution yes offers.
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
  *)
    # Without a question, the installer runs apply, which says the same. With one, it still
    # prints the plan's warnings about lines outside the block.
    if [ -n "$ask" ]; then
      warnings
      case "$last" in
        'The hosts file has these entries already.'*)
          printf '%s\n' "Name resolution is already set up: /etc/hosts has the entries Azure Double needs, and '@PACKAGE@ hosts apply' would change nothing." "To undo it, run: $remove"
          ;;
        *) printf '%s\n' "$last" "$later" ;;
      esac
      exit 0
    fi
    ;;
esac
if [ -n "$ask" ]; then
  echo
  echo "Released Azure clients have Azure's host names built in, such as graph.microsoft.com. To make those names reach Azure Double on this machine, the installer can add entries for them to /etc/hosts, the file the system reads before it asks a DNS server, and let @PACKAGE@ listen on port 443, where the clients send them. This is the change, as '@PACKAGE@ hosts show' prints it:"
  printf '%s\n' "$plan"
  echo
  printf '%s\n' "After this change, the real Azure endpoints at these names are unreachable from this machine until you undo it. To undo it, run: $remove" "Uninstalling with 'sh @INSTALLER@ --uninstall' undoes it too."
  [ -z "$set_aside" ] || echo "The @PACKAGE@ that was installed before has the permission to listen on ports below 1024. If you don't make the change, the installer puts that @PACKAGE@ back, so it keeps the permission."
  if [ -z "$sudo" ]; then
    printf 'Make this change now? [y/N] '
  else
    printf 'Make this change now? sudo may ask for your password. [y/N] '
  fi
  reply=
  read -r reply || true
  case "$reply" in
    [Yy] | [Yy][Ee][Ss]) ;;
    *)
      [ -z "$set_aside" ] || kept
      printf '%s\n' "$later"
      exit 0
      ;;
  esac
fi
# The person answered already, or passed --name-resolution yes, so apply doesn't ask again.
if $sudo "$bin" hosts apply --yes; then
  [ -z "$set_aside" ] || drop_previous
  printf '%s\n' "To undo this, run: $remove"
  exit 0
fi
[ -z "$set_aside" ] || kept
printf '%s\n' "@PACKAGE@ is installed and works, but the installer couldn't make the whole change, for the reason above." "If any part of the change was made, undo it with: $remove" "$later" >&2
exit 1
