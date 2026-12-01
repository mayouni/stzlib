# Testoor

A testing framework based on graphs and tours, for agentic software

*A program is a graph. A test is a tour. The record says what each tour showed.*

## Contents

**Introduction. What your tests can tell you**
A program is a text, called code, that a computer follows, and following it is called running the program; a test is a second, small program that runs the first one and checks its results, so that a mistake is found before the people who use the program meet it; Testoor runs the tests that a team of programmers already has and turns them into evidence, which is what the tests show about the program and how strongly they show it. This book is for a person who writes programs, who checks them, or who decides about them, and it explains each word where it first uses it.

**Part I. A test, step by step**
This part follows one small test from its first line to its last result: what a test is made of, how you write one and run it, what you do when it fails, and what you know when it passes.

1. A test is steps and claims. A test takes a program through a few steps and says, at each step, the result that the program must give; such a statement is called a claim, and Testoor judges each claim separately.
2. Your first test, from start to finish. You copy the Testoor program to your computer, write a test of four lines for a small program, run it, and read, line by line, what Testoor says of each claim.
3. When a claim is false. When the program gives another result than the one that a claim expects, Testoor shows the two results side by side, and you decide which of the two is wrong, the program or the test.
4. What a passing test tells you. A test passes when every one of its claims was true on the day it ran; it tells you nothing about the parts of the program that it did not run, or about the values, called inputs, that it did not give to the program.

**Part II. The tests that Testoor reads**
Testoor is one small program that reads tests in the several ways in which programmers already write them; it was made for Softanza, which is a platform, meaning software that other programs are built on, and for Haro, the programming language of Softanza, meaning the set of words and rules in which its programs are written.

5. One program for every way of writing tests. Programmers write tests in several ways: as a titled example in three parts, what is given, what is done and what must follow; as a plain list of claims; or as expected results written beside the code; Testoor reads all of these and changes no line of them.
6. Expected results written in the code. The result that a line of code must give can be written under that line, as a note that the computer ignores, and Testoor judges each such note as a claim.
7. Thousands of tests, read as they were written. The first tests that Testoor read were those of Softanza's library, which is a large collection of ready-made code: thousands of test files, written in all these ways, and each way that Testoor reads today was first met there.
8. What Testoor does alone, and what Haro adds. For any program, Testoor runs the tests and writes its record, as Parts I to III describe, and keeps a person's verdicts, as Part VII describes, provided the tests write their claims on the screen as lines of ordinary text; for a program written in Haro, Testoor also reads the program's own code, and this is what Parts IV, V, VI and VIII need.

**Part III. The record of a run**
Each time the tests run, Testoor writes a record: its verdict, which means its judgement, on every claim, and the list of the tests that ran and of those that did not.

9. A record of every run. Each run writes one record in two forms, a text for a person and a file for another program, and Testoor gives, when it finishes, one number that tells that other program whether any claim was false.
10. Five verdicts on one claim. Testoor gives each claim one of five verdicts: the claim was true, the result was different, the run did not reach the claim, the claim could not be judged, or it waits for a person; each verdict is counted separately, and this chapter says what to do for each.
11. What ran, and what did not. The record gives two numbers, how many tests the team has and how many ran, and it names each test that did not run, with the reason.

**Part IV. The program drawn as functions and calls**
A program is made of functions, which are named pieces of code, and one function calls another when it asks it to do part of the work; Testoor draws the functions and their calls, and this drawing, which is called a graph, shows which functions the tests ran and which they never ran.

12. Functions as points, calls as lines. Testoor reads the code of a program without running it, and draws each function as a point and each call as a line from one point to another.
13. The paths that the tests ran. A path is a sequence of calls through the graph; Testoor names each path and says which paths the tests ran, while testing tools usually report only the share of the lines of code that ran, as one percentage.
14. Checking the graph against a run. During a run, Testoor notes each function that is called and compares these notes with the graph; it names each call that happened and that the graph did not show.
15. The tests that one change concerns. When a programmer changes a function, the graph gives the tests whose paths pass through that function, and those are the tests to run again.

**Part V. Runs that repeat exactly**
Knowing which functions a test ran is of little use if the test gives a different result each time; Testoor lets a test decide the time, the random choices and the interruptions of its own run, so that the same run happens again whenever it is asked for.

16. A clock that the test sets. A program asks the computer for the time; a test can supply the time itself, hold it still or move it forward by steps, and the program then behaves the same way at every run.
17. A seed for every random choice. A program that chooses at random computes each choice from a starting number, called a seed; a test that gives the same seed gets the same choices, and so the same run.
18. Interruptions of a run, written in advance. A program sometimes starts a second program to help it, and that helper can stop; a test writes down such an interruption before its run, or the time suddenly becoming later, and the moment at which it happens is one of the choices that the seed fixes.

**Part VI. How strong the evidence is**
Evidence can be weak or strong, and Testoor grades it from zero to five: at grade zero Testoor knows that a function exists, at one a test ran it, at two a claim about it was true on one example, at three on many inputs, at four in every case inside a stated limit, and at five a claim is proved for all cases; the last chapter asks whether the tests themselves would catch a mistake.

19. Six grades, from known to proved. Each function and each claim carries the highest grade it has reached, and the first three grades, known, run and true on one example, come from ordinary tests; a team can require a higher grade for the code where a mistake would cost most.
20. Grade three: true on many inputs. A claim can be written for every input of one kind, such as every list of up to ten numbers; Testoor makes hundreds of such inputs, and when the claim is false for one of them, it looks for the smallest input for which it is still false.
21. Three forms of one operation. Softanza's library gives most operations on a list, such as sorting it, in three forms: one changes the list, one gives back a new list, and one lets the next operation follow on the same line; Testoor checks, with inputs that it makes, that the three forms of every such operation give the same result.
22. Grade four: every possible order. When a run has two interruptions, the moments at which they happen can change the result; Testoor runs the test on every possible combination of moments, up to a stated number of steps, and names the simplest one for which a claim is false.
23. Grade five: proved by a checker. A function can run without ever ending; a checker is a program that reads code and proves, without running it, that a claim is true in all cases, and the checker of the Haro language proves, for example, that a function always ends: grade five is the place of such proofs in Testoor's record.
24. Would the tests catch a mistake? Testoor puts an error into a copy of the program, by changing one result at a time, and runs the tests again; a test that still passes would not have caught that mistake.

**Part VII. What a person must check**
Some results reach a person through a sense, as a sound or a picture, and no number in the record can say whether they are right; Testoor keeps such a claim waiting until a person has listened or looked, and records who it was and what they said.

25. A person's verdict, recorded. For a sound, a colour or a written sentence, the evidence is a person's name, the date and their words, and Testoor writes them in the record beside the claim.
26. Four defects found by listening. In the part of Softanza that plays sound, four defects, among them speech that played at twice its speed, were found by a person who listened, while every automatic check reported no error.

**Part VIII. Tests for platforms and for AI agents**
In two cases tests must do more: for a platform, because other programs are built on it, and for an AI agent, which is a program built on artificial intelligence that writes code when a person asks it to; Testoor runs a platform's tests on what is built on it, and it checks what an agent proposes before the proposal is accepted.

27. A platform's tests, run on what is built on it. The claims of a platform should stay true for a program built on it; Testoor runs the platform's tests on that program and names each claim that was true on the platform and is false there.
28. An agent's change, accepted on its tests. A change that an AI agent proposes to a program is accepted when the tests that concern it, found as chapter 15 shows, still pass, and refused, with the false claim named, when one does not; the same rule serves for a person's change.
29. An AI agent proposes, Testoor checks. An AI agent reads the record, explains a failure and drafts new tests; each draft counts only after Testoor has run it and judged its claims.

**Part IX. Adopting Testoor**
A team starts on the first day with the tests it has, keeps the tools it already uses, and gives the people who decide whether a new version of the program goes to its users a report they can read.

30. Testoor in your team. On the first day a team runs the tests it has; in the following weeks it chooses the grade that it requires, makes Testoor run at each change to the program, and adds stronger checks to the code that matters most.
31. Beside the tools a team keeps. Testing tools that programmers use every day, such as JUnit for the Java language and pytest for the Python language, are made of the same few parts; this chapter explains each part, says what Testoor does in its place, and shows how Testoor works beside a tool that the team keeps.
32. A report for those who decide. One page says how much of a program its tests run, and at which grade, in words that a manager reads without knowing the code.

**Part X. How Testoor itself is tested**
A tool that judges tests must be checked too: Testoor's verdicts on cases whose right verdict was decided by hand are stored and compared each time Testoor's own code changes, and every example printed in this book was run by Testoor when the book was made.

33. Testoor's own tests. The part of Testoor that gives verdicts is checked against the stored verdicts, so a change to Testoor that alters one verdict is seen at once.
34. This book, run by Testoor. Every example in this book is a test; the record of the run, printed in this chapter, says which examples ran, which claims were true, and on what date.

**Appendices**
A. The ways of writing a test that Testoor reads
B. The commands: what to type for each thing Testoor does
C. The records that Testoor writes
D. Glossary: every term of this book, with the word used in Testoor's files
