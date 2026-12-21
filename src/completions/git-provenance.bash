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

# Runs git in the repository of the command line: the completion of git has a
# wrapper that follows `git -C <path>` and `--git-dir`.
__git_provenance_git() {
	if [[ ${COMP_WORDS[0]##*/} != git-provenance ]] && declare -F __git >/dev/null; then
		__git "$@"
	else
		git "$@"
	fi 2>/dev/null
}

__git_provenance_refs() {
	echo HEAD
	__git_provenance_git for-each-ref --format='%(refname:short)' refs/heads refs/remotes refs/tags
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
			__git_provenance_reply < <(printf '%s\n' keygen stamp pre-push show resume decode completion)
		fi
		return 0
	fi
	case ${COMP_WORDS[at + 1]} in
	keygen)
		case ${COMP_WORDS[COMP_CWORD - 1]} in
		--encryption) __git_provenance_reply < <(printf '%s\n' symmetric pq x25519 none) ;;
		--obfuscation) __git_provenance_reply < <(printf '%s\n' light full none) ;;
		*)
			[[ $cur != -* ]] ||
				__git_provenance_reply < <(printf '%s\n' --encryption --obfuscation --profile --rotate)
			;;
		esac
		;;
	stamp)
		if [[ $cur == -* ]]; then
			__git_provenance_reply < <(printf '%s\n' --print --force)
		else
			__git_provenance_reply < <(__git_provenance_refs)
		fi
		;;
	resume)
		if [[ $cur == -* ]]; then
			__git_provenance_reply < <(printf '%s\n' --print)
		else
			__git_provenance_reply < <(__git_provenance_refs)
		fi
		;;
	show) ((position > 2)) || __git_provenance_reply < <(__git_provenance_refs) ;;
	pre-push) ((position > 2)) || __git_provenance_reply < <(__git_provenance_git remote) ;;
	completion) ((position > 2)) || __git_provenance_reply < <(printf '%s\n' bash zsh fish) ;;
	esac
	return 0
}

complete -F _git_provenance git-provenance
