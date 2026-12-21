# SPDX-License-Identifier: GPL-2.0-or-later
from copy import deepcopy
import unittest

import m60_trials as lab


class Reversals(unittest.TestCase):
    def test_reference_and_exceptions(self):
        rows=[dict(variant=k, file_bytes=str(size), changed_positions=str(diff), normal="yes",
                   interrupted="yes", rejected_inputs="3") for k,(size,diff) in lab.FILES.items()]
        self.assertEqual(len(rows),8)
        self.assertEqual(lab.reversals(reversed(rows)).count("/3"),8)
        self.assertNotIn("HOLD",lab.reversals(rows))
        for incomplete in (dict(interrupted="no"),dict(normal="no"),dict(rejected_inputs="2")):
            self.assertEqual(lab.reversals([dict(rows[0],**incomplete),*rows[1:]]).count("HOLD"),1)
        for wrong in (rows[:-1],rows*2,*([dict(rows[0],**bad),*rows[1:]] for bad in (
                dict(variant="panel"),dict(interrupted=""),dict(changed_positions="5"),
                dict(file_bytes="1096"),dict(rejected_inputs="4"),dict(extra="1")))):
            with self.assertRaises(ValueError):
                lab.reversals(wrong)


def example(signal="empty", close="Exit", variant="stock"):
    common = dict(input="HDMI-1", signal=signal, first_close=close, variant=variant, run="1", divisor="4")
    main = "0" if signal != "empty" else {"period":"84", "tenth":"49"}.get(variant, "99")
    activity = [dict(**common, window=str(i), after=key, wall_ms="20000", background_ms="195.41",
                     voluntary="130", ui_ms=str(j), ui_voluntary="200", main=main, quiet=main,
                     power="5", no_signal="10", updates="198")
                for i,(key,j) in enumerate(zip(lab.intervals(signal,close), range(10,100,10)),1)]
    dispatch = [dict(**common, opening=str(i), queue_ms="810", drawing_ms=str(ms-810),
                     total_ms=str(ms), close=key, close_queue_ms="354", close_draw_ms="457", close_ms="811")
                for i,(key,ms) in enumerate(zip(lab.closings(close),(2900,924,933,905)),1)]
    return activity, dispatch


class TrialTests(unittest.TestCase):
    def test_infrared_matching_dispatch(self):
        _, keys = example("1080p120")
        dispatch = {"HDMI-1":lab.group(keys,lab.DISPATCH,"keys")}
        base = {k:keys[0][k] for k in lab.COMMON}
        records = []
        sequence = ("Menu","Exit","Menu","Back","Menu","Down","Up","Exit","Menu","Back")
        opening = iter(keys)
        for i, key in enumerate(sequence,1):
            menu = key == "Menu"
            rows = next(opening) if menu else None
            fields = dict(press=str(i),key=key,reports="2",first_ms="291",second_ms="793",max_gap_ms="5",
                          transmit_ms="1005",window_entries="4",window_ms="805" if menu else "310",
                          window_prior_ms="800" if menu else "305",
                          handlers="1",handler_ms="810" if menu else "354",
                          frame_ms=rows["total_ms"] if menu else "811")
            records.append(dict(**base,**fields))
        text = lab.infrared(records,dispatch)
        self.assertIn("793",text)
        self.assertIn("for 4/4 Menu keys",text)
        self.assertIn("for 6/6 other keys",text)
        overlap=[dict(r,second_ms="801") for r in records]
        self.assertIn("for 0/4 Menu keys",lab.infrared(overlap,dispatch))
        self.assertIn("Arrows",text)
        self.assertIn(" - ",lab.infrared([dict(r,second_ms="") for r in records],dispatch))
        for change in ({"second_ms":"1250"},{"transmit_ms":"200"},{"reports":"1"},{"window_entries":"2"},
                       {"first_ms":"889"},{"key":"Down"},{"handler_ms":"825"},{"handlers":"2"},
                       {"frame_ms":"1000"},{"extra":"1"},{"variant":"ceil"},{"window_prior_ms":"811"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                lab.infrared([dict(records[0],**change),*records[1:]],dispatch)
        with self.assertRaises(ValueError):
            lab.infrared(records[:-1],dispatch)
        with self.assertRaises(ValueError):
            lab.infrared(records,{})

    def test_revisit_on_separate_input(self):
        windows, keys = [], []
        for arm in lab.VISITS:
            activity, dispatch = example("1080p120", variant=arm)
            windows.extend(dict(r, input="HDMI-5") for r in activity)
            keys.extend(dict(r, input="HDMI-5") for r in dispatch)
        text = lab.describe(lab.matched(windows, keys, revisit=True), revisit=True)
        self.assertIn("HDMI-5, second visit", text)
        self.assertIn("Server exec", text)
        for w,k,flag in ((windows,keys,False), (windows[9:],keys[4:],True),
                         (windows,dispatch,True), (activity,keys,True)):
            with self.assertRaises(ValueError):
                list(lab.matched(w, k, revisit=flag))
        for values in ({"signal":"empty"},{"variant":"timer"},{"input":"HDMI-1"},
                       {"variant":"period","first_close":"Back"}):
            with self.subTest(values=values), self.assertRaises(ValueError):
                lab.identity(dict(windows[0], **values), revisit=True)

    def test_examples(self):
        text = lab.review(lab.BASE)
        self.assertIn("App 58 ms", text)
        self.assertIn("Zero to 1 ms", text)

    def test_first_separate(self):
        text = lab.describe(lab.matched(*example()))
        line = next(x for x in text.splitlines() if x.startswith("Reference"))
        self.assertEqual(line.split()[1:], ["1","195.41","26.00","30.00","495","2900","924","810","114"])

    def test_actual_order(self):
        for key in ("Back","Exit"):
            text = lab.describe(lab.matched(*example("1080p120",key)))
            self.assertIn(f"after first {key}   UI CPU ms   20.00, 30.00, 40.00",text)
            other = "Back" if key=="Exit" else "Exit"
            self.assertIn(f"after first {other}   UI CPU ms   50.00, 60.00, 70.00",text)

    def test_rapid_input(self):
        groups = []
        for signal,closing,restored in (("1080p120",("Exit","Back")*2,"chart"),("empty",("Exit",)*4,"title")):
            for arm in ("stock","period"):
                for i,(time,close) in enumerate(zip((1782,1480,1485,1472),closing),1):
                    groups.append(dict(input="HDMI-1", signal=signal, first_close="Exit", variant=arm,
                                       run="1", divisor="4", trip=str(i), down_ms="1043",
                                       audio_ms=str(time + (8 if arm=="period" else 0)), close=close,
                                       returned=restored))
        self.assertEqual(lab.rapid(groups).count("+8 ms"),2)
        self.assertIn("1488",lab.rapid(groups))
        for change in ({"trip":"2"},{"down_ms":"1782"},{"audio_ms":"900"},{"returned":"title"},
                       {"variant":"timer"},{"close":"Back"},{"input":"HDMI-5"},{"run":"2"}):
            with self.subTest(change=change),self.assertRaises(ValueError):
                lab.rapid([dict(groups[0],**change),*groups[1:]])
        for rows in (groups[4:],groups[:-1],groups*2,[]):
            with self.assertRaises(ValueError):
                lab.rapid(rows)

    def test_only_the_named_worker(self):
        rows=[]
        for name in lab.WORKERS:
            for mode,jobs in lab.PERIODS.items():
                for index,variant in enumerate(lab.PAIRED,1):
                    for period in jobs:
                        values=(name,mode,index,variant,5200000 if mode=="main" else 2500000,12000,
                                7,period,108,5000,5100,5110,5150,0,2,0,1,0)
                        rows.append(dict(zip(lab.WORKER,map(str,values),strict=True)))
        value=lab.worker_comparison(rows)
        self.assertTrue(all("Worker "+n in value for n in lab.WORKERS))
        self.assertEqual(value.count("Named worker"),8)
        guarded = [dict(row,variant="guard") if row["variant"]=="scoped" else row for row in rows]
        self.assertEqual(lab.worker_comparison(guarded,limited=True).count("Long waits"),8)
        with self.assertRaises(ValueError):
            lab.worker_comparison(guarded)
        with self.assertRaises(ValueError):
            lab.worker_comparison(rows,limited=True)
        for field,content in (("worker","other"),("worker","LumoTiming"),("variant","scoped"),
                              ("sequence","5"),("period_ms","20"),("initial_pause","2")):
            with self.subTest(field=field),self.assertRaises(ValueError):
                lab.worker_comparison([dict(rows[0],**{field:content}),*rows[1:]])
        for invalid in ([],rows[:-1],rows[:len(rows)//2],rows+rows[:1]):
            with self.assertRaises(ValueError):
                lab.worker_comparison(invalid)

    def test_standalone_jobs(self):
        rows = list(lab.read_rows(lab.BASE/"m60-timers.csv", lab.SCHEDULER))
        text = lab.scheduler(rows)
        self.assertEqual(len(rows), 72)
        self.assertIn("short   Callback counts for 5 / 10 / 16 / 25 / 33 / 100 ms periods", text)
        for key,value in (("case","other"),("sequence","0"),("variant","ceil"),("period_ms","20"),
                          ("calls","0"),("minimum_us","8888888"),("initial_pause","1"),("deleted","1"),
                          ("single_pause","1"),("resumed","0"),("resumed_trigger","0"),("duration_us","3000000"),
                          ("process_cpu_us","0"),("voluntary","1")):
            with self.subTest(field=key),self.assertRaises(ValueError):
                lab.scheduler([dict(rows[0],**{key:value}),*rows[1:]])
        for subset in (rows[1:],rows[:-6],rows+rows[:1]):
            with self.assertRaises(ValueError):
                lab.scheduler(subset)

    def test_no_unpaired_trial(self):
        for arm in lab.VARIANTS[1:]:
            loops, presses = example(variant=arm)
            with self.assertRaises(ValueError):
                list(lab.matched(loops,presses))
            a,b = example()
            self.assertEqual(len(list(lab.matched(a+loops,b+presses))),2)
            for row in loops + presses:
                row["run"] = "2"
            with self.assertRaisesRegex(ValueError, "round"):
                list(lab.matched(a+loops,b+presses))

    def test_bad_values(self):
        clean = example()
        for target, key, value in ((0,"input","HDMI-5"),(0,"signal","4k"),(0,"first_close","OK"),
                                   (0,"variant","panel"),(0,"run","0"),(0,"after","Back"),(0,"window","3"),
                                   (0,"wall_ms","21000"),(0,"background_ms","-9"),(0,"ui_ms","5002"),
                                   (0,"quiet","98"),(0,"main","849"),(0,"power","3"),(0,"no_signal","12"),
                                   (0,"updates","0"),(0,"voluntary","unknown"),(0,"bad","extra"),
                                   (1,"close","OK"),(1,"opening","0"),(1,"queue_ms","600"),
                                   (1,"drawing_ms",""),(1,"total_ms","0"),(1,"close_ms","0"),
                                   (1,"close_queue_ms","365"),(1,"close_draw_ms","120"),
                                   (1,"divisor","1")):
            with self.subTest(target=target, key=key):
                samples = deepcopy(clean)
                samples[target][0][key] = value
                with self.assertRaises(ValueError):
                    list(lab.matched(*samples))

    def test_mismatched(self):
        a,b = example()
        c,d = example("1080p120")
        for x,y in ((a,d),(a+a,b),(a[:-1],b),(a,b[:-1]),(a,b+b),(a+c,b),([],[])):
            with self.assertRaises(ValueError):
                list(lab.matched(x,y))


if __name__ == "__main__":
    unittest.main()
