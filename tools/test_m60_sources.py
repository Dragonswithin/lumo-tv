# SPDX-License-Identifier: GPL-2.0-or-later
import unittest

import m60_sources as source
import m60_components as time_use


def records(case, arm="stock"):
    rows = []
    stages = source.STATES if case == "states" else (source.SELECT,)*3 + (source.RESUME,)*3
    for index, stage in enumerate(stages):
        leg, window = divmod(index, 3) if case == "restart" else (0, index)
        row = dict.fromkeys(source.FIELDS, "")
        row.update(case=case, variant=arm, leg=str(leg+1), window=str(window+1), divisor="4",
                   stage=stage, wall_ms="20001", background_ms="12.34", voluntary="30", ui_ms="20",
                   main="0", quiet="0", power="5", no_signal="10", updates="187")
        if stage in source.CHARTS and (case == "states" or window == 2):
            row.update(chart="5", black="10", retained_black="9", retained="9", open="0", unknown="1")
        if stage in source.STATES[4:]:
            row.update(latency_ms="1002")
        if stage == "Disconnected":
            row.update(title_ms="1002", release_ms="502")
        if case == "restart" and window == 2:
            row.update(owner="logwrapper" if arm == "startup" else "init", readings="60", missed="0",
                       exits="1" if arm == "startup" else "2", request_ms="4052", off_ms="45911")
        rows.append(row)
    return rows


class Sources(unittest.TestCase):
    def test_transitions_checked_against_settled_intervals(self):
        data=records("states")
        rows=[]
        for stage in source.STATES[1:]:
            item=dict.fromkeys(source.CHANGE, "0")
            item.update(stage=stage,variant="stock",span_ms="1002",gap_ms="103",intervals="10",
                        main="2",quiet="2",event_pause="1",event_resume="1",timer_change="1",
                        first_low_ms="0",first_high_ms="101",last_low_ms="900",last_high_ms="1002")
            rows.append(item)
        rows[0].update(dict.fromkeys(source.SIGHTINGS,""),main="0",quiet="0")
        report=source.changes(data,rows)
        self.assertIn("none",report)
        self.assertIn("900–1002",report)
        self.assertIn("Empty HDMI-5",report)
        for variant in (rows[1:],rows[:-1],rows*2,rows[::-1],[],[dict(rows[0],main="1"),*rows[1:]]):
            with self.assertRaises(ValueError):
                source.changes(data,variant)
        for bad in (dict(main="0"),dict(main="1"),dict(first_low_ms="220"),dict(last_high_ms="1200"),
                    dict(variant="period"),dict(intervals="2"),dict(stage="Video"),dict(gap_ms="89"),
                    dict(extra="100"),dict(span_ms="1004")):
            with self.subTest(bad=bad),self.assertRaises(ValueError):
                source.changes(data,[*rows[:-1],dict(rows[-1],**bad)])

    def test_complete(self):
        data = (records("states") + records("restart") + records("states", "period")
                + records("restart", "startup"))
        text = source.report(data)
        self.assertIn("Server exec", text)
        self.assertIn("App 58 ms", text)
        self.assertIn("5/10/9", text)
        self.assertIn("first title 1002", text)
        self.assertLess(text.index("Return HDMI-1"), text.index("Reconnected"))

    def test_partial(self):
        for group in ([], records("states")[:-1], records("restart")[:3], records("restart", "ceil"),
                      records("states", "startup"), records("states")*2, records("restart")[::-1]):
            with self.subTest(group=len(group)), self.assertRaises(ValueError):
                source.report(group)

    def test_states(self):
        for index, field, value in ((7, "release_ms", "1111"), (7, "latency_ms", "901"),
                                    (6, "stage", "Reconnected"), (4, "retained_black", "11"),
                                    (4, "retained", "1"), (3, "black", "0"), (0, "power", "1"),
                                    (8, "chart", ""), (5, "leg", "2"), (1, "divisor", "2"),
                                    (0, "private", "1"), (1, "voluntary", "-1"),
                                    (1, "quiet", "100"), (0, "wall_ms", "21000")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                data = records("states")
                data[index][field] = value
                source.report(data)

    def test_remembered_input_is_separate_from_connected_windows(self):
        rows=records("restart")
        empty={key: rows[0][key] for key in source.METRICS}
        empty.update(hold_ms="32220",input1_ms="32012",input5_ms="32117",divisor="4",variant="stock",main="102")
        report=source.remembered(rows,[empty])
        self.assertIn("102.00",report)
        for wrong in ([], [empty, empty], [dict(empty, hold_ms="31000")], [dict(empty, divisor="3")],
                      [dict(empty,input1_ms="")], [dict(empty,input5_ms="33110")],
                      [dict(empty, wall_ms="2000")], [dict(empty, variant="period")],
                      [dict(empty, main="128")], [dict(empty, extra="99")]):
            with self.assertRaises(ValueError):
                source.remembered(rows, wrong)
        with self.assertRaises(ValueError):
            source.remembered(rows+records("restart", "ceil"),[empty])
        with self.assertRaises(ValueError):
            source.remembered([dict(row,stage="Preconnected HDMI-5") if row["leg"]=="2"
                               else row for row in rows],[empty])

    def test_standby(self):
        for index, field, value in ((2, "readings", "0"), (5, "owner", "logwrapper"),
                                    (5, "exits", "1"), (2, "off_ms", "10"), (1, "missed", "0"),
                                    (2, "latency_ms", "500"), (3, "leg", "1"),
                                    (4, "chart", "11"), (5, "power", "x")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                data = records("restart")
                data[index][field] = value
                source.report(data)


def groups(windows):
    for window in windows:
        for name in time_use.LABELS:
            row = {k:window[k] for k in ("case","variant","leg","window","stage")}
            row.update(group=name,state="matched",leaders="1",threads="3",active="2",
                       busiest_switches="20",peak_switches="108",peak_cpu_ms="45.441",
                       cpu_ms="200.551",busiest_ms="155.11",voluntary="128",first_ms="5.3",last_ms="4.0")
            yield row


class ComponentTests(unittest.TestCase):
    def test_stable(self):
        source_rows = records("states") + records("restart") + records("restart","startup")
        results = list(groups(source_rows))
        report = time_use.report(source_rows,results)
        self.assertIn("matched 189",report)
        self.assertIn("Server exec",report)
        self.assertIn("200.55",report)
        self.assertIn("Most switches",report)
        self.assertIn("45.44", report)
        for name in ("absent","changed","regressed","unreadable"):
            results[-1].update(state=name,**dict.fromkeys(time_use.COUNTERS,""))
            self.assertIn("2/3 read",time_use.report(source_rows,results))
            self.assertIn(name,time_use.report(source_rows,results))

    def test_invalid(self):
        original = records("states")
        rows = list(groups(original))
        for k,v in (("leg","2"),("variant","period"),("window","10"),("stage","Video"),
                    ("cpu_ms","1000"),("cpu_ms","1"),("leaders","4"),("group","other"),
                    ("active","4"),("state","slow"),("state","missing"),("state","absent"),
                    ("voluntary","-1"),("first_ms","5.5"),("last_ms","500"),
                    ("busiest_switches","21"),("peak_switches","129"),("peak_cpu_ms","155.11"),
                    ("peak_cpu_ms","155.13"),("busiest_switches","108")):
            with self.subTest(field=k), self.assertRaises(ValueError):
                time_use.report(original, [dict(rows[0],**{k:v}),*rows[1:]])
        for data in ([],rows[:-1],rows*2):
            with self.assertRaises(ValueError):
                time_use.report(original,data)


if __name__ == "__main__":
    unittest.main()
