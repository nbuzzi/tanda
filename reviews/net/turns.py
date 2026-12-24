# A model of the queue of 016: "a tick that is due goes before everything that waits". Times in ms, ten seconds.
def model(tick_every, tick_takes, event_every, event_takes, fair):
    now, next_tick, next_event, queue, served, longest, ticks, was_tick = 0.0, 0.0, 0.0, [], 0, 0.0, 0, False
    while now < 10_000:
        while next_event <= now: queue.append(next_event); next_event += event_every
        due = next_tick <= now
        if due and not (fair and was_tick and queue):
            while next_tick <= now: next_tick += tick_every      # late ones become one
            now += tick_takes; ticks += 1; was_tick = True
        elif queue:
            longest = max(longest, now - queue.pop(0)); now += event_takes; served += 1; was_tick = False
        else: now = min(next_tick, next_event)
    return f'ticks {ticks:4}, events served {served:5}, still waiting {len(queue):5}, longest wait {longest:7.0f} ms'
for takes in (5, 15, 17, 25):
    for fair in (False, True): print(f'tick every 16.7 takes {takes}, 200 events a second of 0.1 ms, {"one event between ticks" if fair else "as written          "}: {model(1000/60, takes, 5, 0.1, fair)}')
