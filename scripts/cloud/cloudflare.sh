# shellcheck shell=bash
# Asks Cloudflare's API: cloudflare <path below /client/v4/>. For the scripts
# beside this one, with the credentials tofu's provider takes too: a token in
# CLOUDFLARE_API_TOKEN, or CLOUDFLARE_EMAIL and CLOUDFLARE_API_KEY. They go to
# curl by a file descriptor, never on its command line.

if [[ -z ${CLOUDFLARE_API_TOKEN:-} && (-z ${CLOUDFLARE_EMAIL:-} || -z ${CLOUDFLARE_API_KEY:-}) ]]; then
  echo "$(basename "$0"): set CLOUDFLARE_API_TOKEN, or CLOUDFLARE_EMAIL and CLOUDFLARE_API_KEY" >&2
  exit 2
fi

cloudflare() {
  curl --silent --show-error --max-time 30 "${@:2}" --header @<(
    if [[ -n ${CLOUDFLARE_API_TOKEN:-} ]]; then
      printf 'Authorization: Bearer %s\n' "$CLOUDFLARE_API_TOKEN"
    else
      printf 'X-Auth-Email: %s\nX-Auth-Key: %s\n' "$CLOUDFLARE_EMAIL" "$CLOUDFLARE_API_KEY"
    fi
  ) "https://api.cloudflare.com/client/v4/$1"
}
