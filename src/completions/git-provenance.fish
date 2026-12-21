# fish completion for git-provenance. The completion of git uses it for
# `git provenance`, too.

# Whether the command is $argv[1] and, with $argv[2], whether the argument
# at that position is being typed.
function __git_provenance_at
    set -l words (commandline -opc)
    test "$words[2]" = "$argv[1]"; or return 1
    test (count $argv) -eq 1; or test (count $words) -eq (math $argv[2] + 1)
end

function __git_provenance_no_command
    test (count (commandline -opc)) -eq 1
end

function __git_provenance_refs
    echo HEAD
    git for-each-ref --format='%(refname:short)' refs/heads refs/remotes refs/tags 2>/dev/null
end

complete -c git-provenance -f
complete -c git-provenance -n __git_provenance_no_command -s h -l help -d 'Print the usage'
complete -c git-provenance -n __git_provenance_no_command -s V -l version -d 'Print the version'
complete -c git-provenance -n __git_provenance_no_command -a keygen -d 'Create key and config'
complete -c git-provenance -n __git_provenance_no_command -a stamp -d 'Attach an encrypted stamp as git note'
complete -c git-provenance -n __git_provenance_no_command -a pre-push -d 'Merge and push the notes ref'
complete -c git-provenance -n __git_provenance_no_command -a show -d 'Decrypt the stamps of a commit or pull request'
complete -c git-provenance -n __git_provenance_no_command -a resume -d 'Continue the agent session that made a branch or pull request'
complete -c git-provenance -n __git_provenance_no_command -a decode -d 'Decrypt a raw stamp'
complete -c git-provenance -n __git_provenance_no_command -a completion -d 'Print the completion script of a shell'

complete -c git-provenance -n '__git_provenance_at keygen' -l encryption -x -a 'symmetric pq x25519 none' -d 'How stamps are encrypted'
complete -c git-provenance -n '__git_provenance_at keygen' -l obfuscation -x -a 'light full none' -d 'How the format of stamps is hidden'
complete -c git-provenance -n '__git_provenance_at keygen' -l profile -x -d 'Add another key, for repositories that choose it'
complete -c git-provenance -n '__git_provenance_at keygen' -l rotate -d 'Replace the key of an existing config or profile'
complete -c git-provenance -n '__git_provenance_at stamp' -l print -d 'Print the stamp without storing it'
complete -c git-provenance -n '__git_provenance_at stamp' -l force -d 'Replace an existing stamp'
complete -c git-provenance -n '__git_provenance_at stamp' -a '(__git_provenance_refs)'
complete -c git-provenance -n '__git_provenance_at show 1' -a '(__git_provenance_refs)'
complete -c git-provenance -n '__git_provenance_at resume' -l print -d 'Only print the command'
complete -c git-provenance -n '__git_provenance_at resume' -a '(__git_provenance_refs)'
complete -c git-provenance -n '__git_provenance_at pre-push 1' -a '(git remote 2>/dev/null)'
complete -c git-provenance -n '__git_provenance_at completion 1' -a 'bash zsh fish'
