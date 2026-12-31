"""Numbers as the coach says them, for every checker that reads a sentence."""
import re

SMALL = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split()
TENS = {w: 20 + 10 * i for i, w in enumerate("twenty thirty forty fifty sixty seventy eighty ninety".split())}
NUMBERS = {w: i for i, w in enumerate(SMALL)} | TENS | {f"{t}-{SMALL[k]}": n + k for t, n in TENS.items() for k in range(1, 10)}
NUMBERS |= {"a hundred": 100, "nothing": 0} | {f"a hundred and {w}": 100 + n for w, n in list(NUMBERS.items()) if n}
N = "(" + "|".join(sorted(map(re.escape, NUMBERS), key=len, reverse=True)) + r"|\d+)"


def value(word):
    return NUMBERS[word] if word in NUMBERS else int(word)


def plain(text):
    """A sentence as the patterns expect it."""
    return re.sub(r"\s+", " ", text.lower().replace("’", "'"))
