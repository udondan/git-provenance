# bash completion for git-provenance, also as `git provenance`.

# Completes the current word with the lines of stdin that start with it.
# `compgen -W` would expand them, and a ref can be named like `$(command)`.
__git_provenance_reply() {
	local line cur=${COMP_WORDS[COMP_CWORD]} suffix=
	# The completion of git leaves adding the space to its functions.
	[[ ${COMP_WORDS[0]##*/} == git-provenance ]] || suffix=' '
	while IFS= read -r line; do
		[[ -n $line && $line == "$cur"* ]] || continue
		printf -v line '%q' "$line"
		COMPREPLY+=("$line$suffix")
	done
}

__git_provenance_refs() {
	echo HEAD
	git for-each-ref --format='%(refname:short)' refs/heads refs/remotes refs/tags 2>/dev/null
}

# The completion of git calls the function of this name for `git provenance`.
_git_provenance() {
	COMPREPLY=()
	local at=0
	while [[ ${COMP_WORDS[at]##*/} != git-provenance && ${COMP_WORDS[at]} != provenance ]]; do
		at=$((at + 1))
		((at < COMP_CWORD)) || return 0
	done
	local position=$((COMP_CWORD - at)) cur=${COMP_WORDS[COMP_CWORD]}
	if ((position == 1)); then
		if [[ $cur == -* ]]; then
			__git_provenance_reply < <(printf '%s\n' --help --version)
		else
			__git_provenance_reply < <(printf '%s\n' keygen stamp pre-push show decode completion)
		fi
		return 0
	fi
	case ${COMP_WORDS[at + 1]} in
	stamp)
		if [[ $cur == -* ]]; then
			__git_provenance_reply < <(printf '%s\n' --print --force)
		else
			__git_provenance_reply < <(__git_provenance_refs)
		fi
		;;
	show) ((position > 2)) || __git_provenance_reply < <(__git_provenance_refs) ;;
	pre-push) ((position > 2)) || __git_provenance_reply < <(git remote 2>/dev/null) ;;
	completion) ((position > 2)) || __git_provenance_reply < <(printf '%s\n' bash zsh fish) ;;
	esac
	return 0
}

complete -F _git_provenance git-provenance
