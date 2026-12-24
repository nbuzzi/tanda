cd "$(dirname "$0")/.."; I=$(docker images --format '{{.Repository}}:{{.Tag}}' | grep -E '^python:3' | head -1); echo "image: $I"
I=${I:-$(docker images --format "{{.Repository}}:{{.Tag}}" | grep "^ubuntu:26" | head -1)}
docker run --rm --cpus 2 --memory 4g --network none -v /usr:/usr:ro -v "$PWD/review:/r:ro" -v "$PWD/target/release/tanda:/tanda:ro" -e TANDA=/tanda -e PYTHONDONTWRITEBYTECODE=1 "$I" python3 /r/${1:-names.py}
