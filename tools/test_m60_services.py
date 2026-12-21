# SPDX-License-Identifier: GPL-2.0-or-later
import unittest

import m60_services as lab


def session(case,arm):
    optional = case in lab.OPTIONAL
    stages = lab.PHASES[:1] if case in lab.PASSIVE else lab.PHASES
    initial = 2 if case in ("tcp","udp") else 1
    fault = case in ("missing","early")
    for phase in stages:
        off = phase == "stopped"
        after = phase == "started"
        on = int(optional or (after or not fault and not off))
        owner = ("init" if arm=="stock" else "logwrapper") if on else "incomplete"
        count = initial - int(off) if optional else on
        new = int(after)
        entry = dict(case=case, variant=arm, phase=phase, readings=14, states=1, managers=on,
                     servers=on+1, owner=owner, startup_exit=int(arm=="stock") if on else "",
                     wrapper_exit=1 if on else "", other_exits=0 if on else "",
                     target=count, kept=count-new, new=new, other_kept=1, ui_kept=1,
                     server_kept=2 if optional or not fault and phase=="stable" else 1,
                     through=1,private_kib=count*64 if optional and count else "",
                     exercise={"missing":"absent","early":"exit23","reply":"power","finish":"power"}.get(case,"ordinary"),
                     service_misses=0,storage_reads=162,storage_misses=1,watchdog=4,
                     after_start="" if case in lab.PASSIVE else 1,standby=1)
        entry.update({k:"" for k in lab.COMPANIONS + lab.RETRIES})
        for role,number in (("browser",3),("cast",5)):
            entry.update({role:number,role+"_peak":number,role+"_kept":number,role+"_same_end":1})
        if fault:
            entry.update(before_stop=0,after_stop=1)
        if case in lab.WITH_COMPANION:
            entry.update(companions=count, linked=count, companion_kept=count-new, companion_kib=92 if count else "")
        yield {k:str(v) for k,v in entry.items()}


def data(case):
    arms = ("stock","startup") if case in lab.PAIR else ("stock",)
    return [row for arm in arms for row in session(case,arm)]


class ServicesTests(unittest.TestCase):
    def test_exit_request_is_not_evidence_of_replacement(self):
        rows=data("finish")
        rows[2].update(kept="1", new="0",server_kept="2")
        report=lab.report(rows)
        self.assertIn("HOLD returned",report)
        self.assertIn("New managers 0, original servers 2, both power replies confirmed yes",report)
        self.assertIn("New managers 1, original servers 1",report)

    def test_client_observations_include_transitions(self):
        rows = data("reply")
        for row in rows[3:]:
            row["browser_peak"] = "4"
        result = lab.report(rows)
        self.assertIn("peak 4, minimum original members 3, same final set yes",result)
        self.assertNotIn("HOLD",result)
        for role,v in (("browser_kept","2"),("cast_same_end","0")):
            changed = [dict(r,**{role:v}) for r in rows]
            self.assertIn("HOLD "+role.split("_")[0],lab.report(changed))
        for role,v in (("browser_peak","2"),("cast_same_end","3"),("cast_kept","6"),("cast","4")):
            with self.assertRaises(ValueError):
                lab.report([dict(rows[0],**{role:v}),*rows[1:]])

    def test_automatic_restart_stays_visible(self):
        current = data("early")
        for row in current[:3]:
            row.update(before_stop="1",first_retry_ms="5200")
        current[0].update(managers="1",servers="2",owner="init",target="1",kept="1",
                          server_kept="2",startup_exit="1",wrapper_exit="1",other_exits="0")
        report = lab.report(current)
        self.assertIn("HOLD initial, retried", report)
        self.assertIn("1 / 1    First retry after 5200 guest ms", report)
        for key,value in (("first_retry_ms","100"),("before_stop","0"),("after_stop","0")):
            with self.subTest(field=key), self.assertRaises(ValueError):
                lab.report([dict(current[0], **{key:value}), *current[1:]])


    def test_each_scenario(self):
        for case in lab.ORDER:
            with self.subTest(case=case):
                report = lab.report(data(case))
                self.assertNotIn("HOLD",report)
                self.assertIn(lab.LABELS[case],report)
                self.assertEqual("Private KiB in selected" in report, case in lab.OPTIONAL)

    def test_negative_outcomes_remain_visible(self):
        for case,i,change,field in (
                ("rest",1,{"server_kept":"0"},"stopped"),
                ("rest",5,{"through":"0"},"returned"),
                ("rest",5,{"owner":"init"},"final"),
                ("finish",2,{"server_kept":"0"},"returned"),
                ("finish",2,{"new":"0","kept":"1"},"returned"),
                ("early",3,{"states":"2"},"steady"),
                ("survey",0,{"wrapper_exit":"2"},"initial"),
                ("tcp",1,{"other_kept":"0"},"unaffected"),
                ("tcp",2,{"ui_kept":"0"},"interface"),
                ("udp",2,{"through":"0"},"returned"),
                ("provision",1,{"companions":"1","companion_kept":"1","companion_kib":"80"},"companion"),
                ("helper",2,{"linked":"0"},"companion"),
                ("helper",2,{"kept":"1","new":"0"},"returned")):
            rows = data(case)
            rows[i].update(change)
            with self.subTest(case=case,change=change):
                report = lab.report(rows)
                self.assertIn("HOLD",report)
                self.assertIn(field,report)
        rows = data("early")
        for row in rows:
            row["exercise"] = "unconfirmed"
        self.assertIn("HOLD exercise",lab.report(rows))
        rows = data("serial")
        for row in rows:
            row["after_start"] = "0"
        self.assertIn("HOLD watchdog",lab.report(rows))

    def test_incomplete_data_are_errors(self):
        rows = data("early")
        for broken in ([],rows[:3],rows+rows[:1],rows[:-1],[rows[1],rows[0],*rows[2:]]):
            with self.assertRaises(ValueError):
                lab.report(broken)
        for i,k,v in ((0,"case","ssh"),(0,"phase","unseen"),(0,"extra","1"),(1,"owner","init"),
                      (1,"wrapper_exit","0"),(2,"wrapper_exit",""),(2,"states","0"),
                      (2,"readings","2"),(2,"storage_reads","1"),(2,"service_misses","2"),
                      (1,"standby","0"),(0,"kept","5"),(2,"exercise","absent"),(1,"target","1"),
                      (0,"through","0"),(2,"private_kib","54"),(0,"ui_kept","0")):
            bad = data("early")
            bad[i][k] = v
            with self.subTest(key=k,value=v),self.assertRaises(ValueError):
                lab.report(bad)
        bad = data("provision")
        bad[1]["private_kib"] = "0"
        with self.assertRaises(ValueError):
            lab.report(bad)
        for field,value in (("companions","2"),("linked","2"),("companion_kept","0"),("companion_kib","")):
            bad = data("helper")
            bad[0][field] = value
            with self.assertRaises(ValueError):
                lab.report(bad)
        with self.assertRaises(ValueError):
            lab.report(list(session("tcp","startup")))


if __name__ == "__main__":
    unittest.main()
