#!/usr/bin/env bash
# Builds the sample repository "ryokan" and its second worktree "ryokan-tea" in a new folder: make-ryokan.sh DIR
#
# The newest commit is always 16 hours old, so a new recording shows the ages of the last one. The SHAs differ.
# It writes only below DIR, stops if DIR exists, and reads no git configuration of this machine.
set -euo pipefail

[[ $# == 1 ]] || { sed -n '2,5p' "$0" >&2; exit 2; }
[[ ! -e $1 ]] || { echo "$1 exists already. Remove it or name another folder." >&2; exit 1; }
mkdir -p "$1"
root=$(cd "$1" && pwd -P)
now=$(date +%s)

export HOME=$root GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=mei GIT_AUTHOR_EMAIL=mei@example.com
export GIT_COMMITTER_NAME=mei GIT_COMMITTER_EMAIL=mei@example.com

commit() { # commit HOURS_AGO MESSAGE
  # The 10 minutes keep an age from changing while the recording runs.
  local date="$((now - $1 * 3600 - 600)) +0900"
  git add -A
  GIT_AUTHOR_DATE=$date GIT_COMMITTER_DATE=$date git commit -q -m "$2"
}

git init -q -b main "$root/ryokan"
cd "$root/ryokan"
git config core.precomposeunicode true
mkdir docs src

printf '# Ryokan\n\nRooms with a view.\n' > README.md
cat > src/room.rs <<'RS'
/// A room and the seats by its window.
pub struct Room {
    pub name: String,
    pub chairs: u8,
}

impl Room {
    pub fn view(&self) -> &'static str {
        // Nobody is asked to do anything here.
        if self.chairs == 0 { "wall" } else { "garden" }
    }

    pub fn is_quiet(&self) -> bool {
        self.chairs < 4
    }
}
RS
commit 255 'feat(room): put chairs by the window'

echo 'Breakfast is at eight.' > docs/guests.md
commit 135 'docs: say when breakfast is'
git branch old-bath

git switch -q -c tea-corner
echo 'pub const CUPS: u8 = 2;' > src/tea.rs
commit 64 'feat(tea): set out two cups'
echo 'pub const LEAVES: &str = "hojicha";' >> src/tea.rs
commit 17 'feat(tea): choose the leaves'

git switch -q main
echo '朝食は八時です。' >> docs/guests.md
commit 41 'docs: 朝食の時間を日本語でも書く'
printf '# Ryokan\n\nRooms with a view of the garden.\n' > README.md
commit 16 'docs(readme): name the garden'

# The other task: a worktree with one change that is not committed.
git worktree add -q "$root/ryokan-tea" tea-corner
echo '// steep for 30 seconds' >> "$root/ryokan-tea/src/tea.rs"

# The task at hand: one staged file, one changed file, one new file.
echo 'slippers: 4' > docs/entrance.yaml
git add docs/entrance.yaml
sed -i.bak -e 's/"garden" }/"garden and pond" }/' -e 's/self.chairs < 4/self.chairs <= 2/' src/room.rs
rm src/room.rs.bak
echo '椅子は二つ。' > docs/広縁.md
