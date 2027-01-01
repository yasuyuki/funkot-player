"""The now-playing rules that meet the contract, or break one rule named as their fault."""

NOW_PLAYING_FAULTS = {
    # Fault: the rule it breaks
    "audition_title_shown": "an audition shows its track",
    "pause_hides_title": "a paused track is no longer current",
    "paused_is_playing": "a paused track counts as playing",
    "incoming_title_shown": "the incoming track shows before the transition ends",
    "blank_title_shown": "a blank title is not replaced by the filename",
    "spaces_kept": "the spaces around a tag stay",
    "missing_artist_named": "a missing artist gets a placeholder",
    "invalid_port_replaced": "an invalid port is replaced by a fixed one",
    "zero_listens": "port 0 listens on a free port",
    "listens_everywhere": "the listener is reachable from the network",
    "path_before_host": "a foreign request learns which paths exist",
    "method_before_host": "a foreign request learns which methods exist",
    "origin_accepted": "a browser page reads the track",
    "any_host_accepted": "a request for another host name is answered",
    "first_host_wins": "a second Host header is ignored",
    "large_request_accepted": "a request has no size limit",
    "bad_text_accepted": "a request that is not UTF-8 is answered",
    "old_http_accepted": "HTTP/1.0 is answered",
}


def project(broken, item, incoming, phase, auditioning):
    """Return the now-playing response for a track without tags."""
    if auditioning and broken != "audition_title_shown":
        item = None
    if phase == "paused" and broken == "pause_hides_title":
        item = None
    if incoming and item and broken == "incoming_title_shown":
        item = incoming
    heard = phase == "playing" or (phase == "paused" and broken == "paused_is_playing")
    return {"version": 1, "title": item or "", "artist": "",
            "playing": item is not None and heard}


def answer(broken, query):
    if query["kind"] == "metadata":
        return _metadata(broken, **{k: v for k, v in query.items() if k != "kind"})
    if query["kind"] == "port":
        return {"listen": _listen(broken, query["setting"])}
    return {"status": _status(broken, bytes(query["bytes"]), query["port"])}


def _metadata(broken, path, title, artist):
    def text(tag):
        return tag if broken == "spaces_kept" and tag and tag.strip() else (tag or "").strip()

    title = title if broken == "blank_title_shown" and title else text(title)
    artist = text(artist) or ("Unknown artist" if broken == "missing_artist_named" else "")
    return {"title": title or path.rsplit("/", 1)[-1], "artist": artist}


def _listen(broken, setting):
    if setting is None:
        return None
    port = int(setting) if setting.isdecimal() else -1
    if port > 65535 or port < 0:
        if broken != "invalid_port_replaced":
            return None
        port = 43123
    if port == 0 and broken != "zero_listens":
        return None
    return f"{'0.0.0.0' if broken == 'listens_everywhere' else '127.0.0.1'}:{port}"


def _status(broken, request, port):
    if len(request) >= 8192 and broken != "large_request_accepted":
        return 400
    try:
        text = request.decode("utf-8", "replace" if broken == "bad_text_accepted" else "strict")
    except UnicodeDecodeError:
        return 400
    head, end, _ = text.partition("\r\n\r\n")
    line, *headers = head.split("\r\n")
    parts = line.split(" ")
    versions = ("HTTP/1.1", "HTTP/1.0") if broken == "old_http_accepted" else ("HTTP/1.1",)
    if not end or len(parts) != 3 or parts[2] not in versions:
        return 400
    if any(":" not in header for header in headers):
        return 400
    method, path, _ = parts
    if broken == "path_before_host" and path != "/now-playing":
        return 404
    if broken == "method_before_host" and method != "GET":
        return 405
    fields = [(name.lower(), value.strip().lower())
              for name, _, value in (header.partition(":") for header in headers)]
    hosts = [value for name, value in fields if name == "host"]
    if broken == "first_host_wins":
        hosts = hosts[:1]
    own = {f"{name}:{port}" for name in ("127.0.0.1", "localhost")}
    if port == 80:
        own |= {"127.0.0.1", "localhost"}
    if len(hosts) != 1 or (hosts[0] not in own and broken != "any_host_accepted"):
        return 403
    if "origin" in dict(fields) and broken != "origin_accepted":
        return 403
    if method != "GET":
        return 405
    return 200 if path == "/now-playing" else 404
