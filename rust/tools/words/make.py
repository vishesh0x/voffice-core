#!/usr/bin/env python3
"""Makes the two word files of the core from Open English WordNet (https://en-word.net, 2026 edition).

    git clone --depth 1 --branch 2026-edition https://github.com/globalwordnet/english-wordnet
    python3 tools/words/make.py <that folder> <index.sense of Princeton WordNet 3.1>      run in rust/

The licences are in core/src/docs/words/LICENSE.txt. The second file gives only numbers: how often a common text uses each
meaning, so that the most common meaning comes first. Open English WordNet has no such numbers. All words, groups and
meanings come from Open English WordNet.

It writes core/src/docs/words/:
  thesaurus.bin   groups of words with the same meaning, for docs/thesaurus.rs. In small parts, each with deflate, so that a
                  search opens two or three parts and not the whole list.
  classes.txt     the words that people write often, each with what it can be: n noun, v verb, a adjective, r adverb. A capital
                  letter says that it is seldom that. For docs/english.rs.

Left out: names, words with digits, the words of BAD_WORDS, and groups that are marked as an insult, as vulgar or as a word of
the past, that are an insult with no mark, or that are about sex.
"""
import collections, glob, multiprocessing, os, re, struct, sys, zlib
import yaml

SRC, COUNTS, OUT = sys.argv[1], sys.argv[2], "core/src/docs/words"
IN_WORDS, IN_GROUPS = 400, 256      # how many lines a part has
BAD_MARK = {"disparagement", "obscenity", "ethnic_slur", "vulgarism", "archaism"}
BAD_TEXT = re.compile(r"offensive (term|name|word|terms|names|words)|disparag|ethnic slur|obscene|vulgar|sexual|prostitut|genital|promiscu|"
                      r"stupid person|homosexual|lesbian|\bcoit|copulat|excrement|feces|defecat|urinat|\banus\b|buttocks|penis|vagina|"
                      # An insult without the mark of one.
                      r"terms for a \(young\) woman|mentally retarded|mental age|rich in melanin|poor White|childish or unassertive|feminine qualities|"
                      r"Romanism|acknowledge your god|acknowledging the God|elderly unmarried|unmarried woman|disabled in the feet|markedly small$|"
                      r"bowel movement|resembles a Romani|half-breed|limited mental", re.I)
# Words that are never a suggestion. The other words of their groups stay.
BAD_WORDS = set("commie bolshy tit boob titty knocker crap crapper piss pissed pissing ca-ca shit shitty turd fart arse asshole gimpy negro negroid darky wench "
                "pantywaist gipsy gypsy romish popish papist papistic papistical faggot fagot midget retarded retard imbecile imbecilic cretin cripple "
                "bastard bitch bitchy whore slut harlot strumpet spastic half-breed half-caste mulatto goy shiksa oriental squaw redskin nigger kaffir coolie "
                "fuck fucking fucker screw-up cunt cock-up bugger buggery sod wanker prick".split())

groups, field = {}, {}
SHORT = {"n": "n", "v": "v", "a": "a", "s": "a", "r": "r"}


def load(name):
    with open(name, encoding="utf-8") as f:
        return yaml.load(f, Loader=getattr(yaml, "CSafeLoader", yaml.SafeLoader))


names = sorted(f for f in glob.glob(os.path.join(SRC, "src/yaml/*.yaml")) if "name" not in os.path.basename(f))
with multiprocessing.Pool() as pool:
    files = dict(zip(names, pool.map(load, names, chunksize=1)))
used, total, order, classes = {}, collections.Counter(), {}, collections.defaultdict(collections.Counter)
# How many times each meaning is in the texts that Princeton marked: only for the order (the edition has no such numbers).
counts = {}
for line in open(COUNTS):
    key, at, nth, count = line.split()
    counts[key] = int(count)
for name, data in files.items():
    base = os.path.basename(name)
    if base.startswith(("adj.", "adv.", "noun.", "verb.")):
        for key, g in data.items():
            groups[key] = g
            field[key] = base
for name, data in files.items():
    if os.path.basename(name).startswith("entries"):
        for word, kinds in data.items():
            word = str(word)
            for k, v in kinds.items():
                k = SHORT.get(k.split("-")[0])
                for nth, m in enumerate(v.get("sense", []) if k else []):
                    n = counts.get(m["id"], 0)
                    used[word, m["synset"]], order[word, m["synset"]] = n, nth
                    total[word] += n
                    classes[word][k] += n


def bad(key):
    g = groups[key]
    if any(BAD_TEXT.search(t.split('"')[0]) for t in g["definition"][:1]):
        return True
    return any(groups[t]["members"][0] in BAD_MARK for t in g.get("exemplifies", []) if t in groups)


def fit(w):
    return re.fullmatch(r"[a-z][a-z' .-]*", w) and not w.endswith(".") and len(w) < 32 and not BAD_WORDS & set(w.split())


def by_use(key):
    words = [str(w) for w in groups[key]["members"]]
    return sorted((w for w in dict.fromkeys(words) if fit(w)), key=lambda w: (-used.get((w, key), 0), -total[w]))


senses, heads = [], collections.defaultdict(list)
for key in sorted(groups):
    if bad(key):
        continue
    g = groups[key]
    own, near = by_use(key), []
    for t in g.get("similar", []):
        if t in groups and not bad(t):
            near += [w for w in by_use(t) if w not in own][:2]
    # The most common of the words that are near: the edition has them in no useful order.
    near = [w for w in sorted(dict.fromkeys(near), key=lambda w: -total[w]) if total[w] > 0][:8]
    if not own or len(own) + len(near) < 2:
        continue
    # The thousands of names of animals, plants and substances that no common text has.
    if field[key] in ("noun.animal.yaml", "noun.plant.yaml", "noun.substance.yaml") and not any(total[w] for w in own):
        continue
    meaning = re.sub(r"\s+", " ", str(g["definition"][0])).strip(" ;:")
    if len(meaning) > 70:
        meaning = meaning.split(";")[0].strip()
    if len(meaning) > 90:
        meaning = meaning[:88].rsplit(" ", 1)[0].rstrip(",;:") + "…"
    i = len(senses)
    senses.append("%s|%s|%s|%s" % (SHORT[key[-1]], ",".join(own), ",".join(near), meaning.replace("|", "/")))
    for w in own:
        heads[w].append((-used.get((w, key), 0), order.get((w, key), 99), i))


def parts(lines, n):
    pack = []
    for i in range(0, len(lines), n):
        c = zlib.compressobj(9, zlib.DEFLATED, -15)
        pack.append((lines[i], c.compress("\n".join(lines[i:i + n]).encode()) + c.flush()))
    return pack


word_lines = ["%s\t%s" % (w, " ".join(str(i) for *_, i in sorted(v)[:10])) for w, v in heads.items()]
word_lines.sort(key=lambda s: s.split("\t")[0].encode())
wp, gp = parts(word_lines, IN_WORDS), parts(senses, IN_GROUPS)
index, body = struct.pack("<HHH", len(wp), len(gp), IN_GROUPS), b""
for first, data in wp:
    w = first.split("\t")[0].encode()
    index += struct.pack("<IIB", len(body), len(data), len(w)) + w
    body += data
for _, data in gp:
    index += struct.pack("<II", len(body), len(data))
    body += data
with open(os.path.join(OUT, "thesaurus.bin"), "wb") as f:
    f.write(struct.pack("<I", len(index)) + index + body)

# Words that are newer than the texts in which WordNet counted, or that it did not meet there.
MORE = {"n": "email app website laptop smartphone password file folder printer keyboard browser internet video photo selfie blog username login "
             "database server software hardware spreadsheet slide template invoice receipt employee employer colleague deadline chair sofa fridge "
             "bus scooter bike airport visa passport semester syllabus exam homework teammate customer client vendor startup mistake sentence paragraph "
             "document attachment link message notification umbrella ticket sandwich mobile charger battery screen tablet camera camel rupee lakh crore "
             "friend sister brother cousin uncle aunt grandmother grandfather neighbour classmate roommate",
        "v": "email download upload install update delete login click scroll type save edit print scan attach forward reply",
        "a": "online offline digital mobile"}
for k, l in MORE.items():
    for w in l.split():
        classes[w][k] = max(classes[w][k], 2)
rows = []
for w, c in sorted(classes.items()):
    if not re.fullmatch(r"[a-z]{2,20}", w) or max(c.values()) < 1:
        continue
    top = sum(c.values())
    rows.append(w + " " + "".join(k if n >= 1 and n * 25 >= top else k.upper() for k, n in sorted(c.items()) if n > 0 or k in "nva"))
open(os.path.join(OUT, "classes.txt"), "w").write("\n".join(rows) + "\n")
print(len(heads), "words,", len(senses), "groups,", os.path.getsize(os.path.join(OUT, "thesaurus.bin")), "bytes;", len(rows), "words with classes,",
      os.path.getsize(os.path.join(OUT, "classes.txt")), "bytes")
