# Testoor

A testing framework for agentic software: every program a graph, every test a tour

*An agent writes the code. A tour tests it. A person reads the record.*

## Contents

**Introduction. When programs write programs**
A program is a text, called code, that a computer follows, and following it is called running the program; software is another word for programs. A test is a second, small program that runs the first one and checks its results. Today, part of the code is written by AI agents: an AI agent is a program that writes code by itself when a person asks it to in ordinary words, and AI stands for artificial intelligence. This book calls software that is written and changed this way agentic software; no person has read every line of it, so what a person can know about it comes from its tests. Testoor is a testing framework, which is a program together with a way of writing tests: it reads each test as a tour, which is a list of steps through the program, with a statement at each step of the result that the program must give; it sees the program as a graph, which is a drawing of points joined by lines; and it writes down what each tour showed. This book is for a person who writes programs, who checks them, or who decides whether they go to their users, and it explains each word where it first uses it.

**Part I. A test is a tour**
A person or an AI agent writes a test, and Testoor reads it as a tour; this part follows one small test from its first line to its last result.

1. A test, read as a tour. Testoor reads a test as a tour: the tour takes a program through a few steps and says, at each step, the result that the program must give; such a statement is called a claim, and Testoor judges each claim separately.
2. Your first test, from start to finish. You copy the Testoor program to your computer and write a test of four lines for a small program, in Testoor's own way of writing one: what is given, what is done, and what must follow; you run it as a tour and read, line by line, what Testoor says of each claim.
3. When a claim is false. When the program gives another result than the one that a claim expects, Testoor shows the two results side by side, and you decide which of the two is wrong, the program or the test.
4. What a passing tour tells you. A tour passes when every one of its claims was true on the day it ran; it tells you nothing about the parts of the program that it did not run, or about the values, called inputs, that it did not give to the program.

**Part II. A program is a graph**
A program is made of functions, which are named pieces of code, and one function calls another when it asks it to do part of the work; drawn as points and lines, the functions and their calls are the graph of the program, and on it Testoor shows which functions each tour ran and which functions no tour ran. Testoor draws this graph itself for a program written in Haro, the programming language of Softanza, and takes it from another tool for a program in another language.

5. Functions as points, calls as lines. Testoor reads the code of a program without running it, and draws each function as a point and each call as a line from one point to another.
6. The paths that a tour takes. Each step of a tour calls functions, which call others: this sequence of calls is a path on the graph; Testoor names each path and says which paths the tours took, while the usual testing tools, which chapter 33 presents, give one percentage, the share of the lines of code that ran.
7. Checking the graph against a run. The name of the function to call is sometimes computed while the program runs, so a reading of the code cannot see that call; during a run, Testoor notes each function that is called, compares these notes with the graph, and names each call that the graph did not show.
8. Which tours to run after a change. When a programmer or an AI agent changes a function, the graph gives the tours whose paths pass through that function, and those are the tours to run again.
9. What Testoor does for any program. Testoor runs the tours of any program and judges their claims. It draws the graph itself for a program written in Haro: Haro is a programming language, which is a set of words and rules for writing programs, and it belongs to Softanza, a platform, which is software that other programs are built on, and for which Testoor was made. For a program in another language, Testoor takes the list of functions and calls from a tool of that language, and every chapter that uses the graph then applies.

**Part III. The record of a run**
Each time the tours run, Testoor writes a record that a person can read and that an AI agent can read too: its verdict, which means its judgement, on every claim.

10. A record of every run. Each run writes one record in two forms, a text for a person and a file for a program or an AI agent; when it finishes, Testoor also gives one number to the program that started it, and this number is zero when no claim was false.
11. Five verdicts on one claim. Testoor gives each claim one of five verdicts: the claim was true, the result was different, the run did not reach the claim, the claim could not be judged, or a person has not yet judged it; each verdict is counted separately, and this chapter says what to do for each.
12. What ran, and what did not. The record gives two numbers, how many tests a team of programmers has and how many ran as tours, and it names each one that did not run, with the reason.

**Part IV. The tests a team already has**
A team does not write its tests again: Testoor reads tests in more ways than its own, and a team that builds on a platform also has the tests of that platform.

13. More than one way of writing a test. Besides its own way, Testoor reads two other ways of writing a test: a list of claims, one on each line, and expected results written beside the code; it runs all of them as tours and changes no line of them. A test written for another testing tool keeps running in that tool, beside Testoor, as chapter 33 shows.
14. Expected results written in the code. The result that a line of code must give can be written under that line, as a note that the computer ignores, and Testoor judges each such note as a claim.
15. The first tests that Testoor read. They were the thousands of test files of Softanza's library, which is a large collection of ready-made code; the three ways of writing a test that Testoor reads were all met there.
16. The platform's tests, run on your program. A program built on a platform, such as a program written with Softanza's library, should give the results that the platform's own tests expect; Testoor runs those tests on the program, as tours, and names each claim that was true on the platform and is false there.

**Part V. Runs that repeat exactly**
A tour that fails once and passes the next time cannot be studied, by a person or by an AI agent; Testoor lets a test decide what changes from one run to the next, the time, the random choices and the interruptions, so that the same run happens again whenever it is asked for.

17. A clock that the test sets. A program asks the computer for the time; a test can supply the time itself, hold it still or move it forward by steps, and the program then behaves the same way at every run.
18. A seed for every random choice. A program that chooses at random computes each choice from a starting number, called a seed; a test that gives the same seed gets the same choices, and so the same run.
19. Interruptions written in advance. A program often starts a second program to do part of its work, and that second program can stop without warning; a test can say in advance that it stops at the third step, and Testoor makes it stop at that step in every run; a test can also say that the computer's clock jumps forward.

**Part VI. How strong the evidence is**
What the tours show about a program is called evidence, and evidence can be weak or strong; Testoor gives it one of six grades, and the last chapter of this part asks whether the tests themselves would find a mistake.

20. Six grades of evidence. The grades are numbered from zero to five: at zero Testoor has listed a function, at one a tour ran it, at two a claim about it was true for one input, at three a claim was true for many inputs, at four it was true for every input inside a limit, and at five it is proved for all inputs; ordinary tours give the three lowest grades, and a team can require a higher one for the code where a mistake would cost most.
21. True for many inputs. A claim can be written for every input of one kind, such as every list of up to ten numbers; Testoor makes hundreds of such lists, and when the claim is false for one of them, it looks for the smallest list for which it is still false, because a small one is easier for a person to understand.
22. Three ways to order a list. Softanza's library lets a programmer put a list in order in three ways: change the list itself, get a new list and keep the old one, or continue with another instruction on the same line; the three must give the same order, and Testoor checks it with hundreds of lists that it makes, which gives grade three, true for many inputs, to this operation and to every other one that the library gives in three ways.
23. True for every input inside a limit. There are only fifteen lists of up to three items when each item is one of two values: Testoor tries all fifteen, and a claim that is true for each of them is true for every input inside that limit; it does the same for every pair of steps at which two interruptions can happen.
24. Proved by a checker. A checker is a program that reads code and proves, without running it, that a claim is true for all inputs; the checker that comes with Haro proves, for example, that a function always ends, where a function could run without ever ending; grade five is the name that Testoor's record gives to such a proof.
25. Would the tests find a mistake? Testoor puts a mistake into a copy of the program on purpose, by changing one result at a time, and runs the tours again; a tour that still passes would not have found that mistake.

**Part VII. What a person must check**
Some results reach a person through a sense, as a sound or a picture, and no number in the record can say whether they are right: a person must still do this part of testing, whoever wrote the code; Testoor keeps such a claim waiting until a person has listened or looked, and records who it was and what they said.

26. A person's verdict, recorded. For a sound, a colour or a written sentence, the evidence is a person's name, the date and their words, and Testoor writes them in the record beside the claim.
27. Four mistakes found by listening. In the part of Softanza that plays sound, four mistakes, among them speech that played at twice its speed, were found by a person who listened, while every test passed.

**Part VIII. When an AI agent changes the code**
When an AI agent writes or changes code, no person reads every line, and three questions follow, one for each of the first three chapters of this part: how strong the evidence must be, whether the tours still pass, and whether the agent changed a claim to make its tour pass.

28. Stronger evidence for an agent's change. A team sets the lowest grade of evidence that it accepts for a change, and it can set a higher one for a change that it declares as made by an AI agent; Testoor refuses a run in which a function that the change concerns has a lower grade, and names the function.
29. An agent's change, accepted if its tours pass. A change that an AI agent proposes to a program is accepted when the tours that concern it, found as chapter 8 shows, still pass, and refused, with the false claim named, when one does not.
30. A claim that an agent removed or rewrote. An agent that cannot make a claim true could remove the claim, or rewrite it; Testoor compares the record of the run after a change with the record of the run before it, and names each claim that is no longer there, for a person to judge.
31. Proposals that wait for a person. Testoor prepares the work of whoever repairs a mistake, a person or an AI agent: for a claim that was false it names the functions to suspect, and for a function that no tour runs it drafts a test of six lines, which holds no claim until a person writes one.

**Part IX. Starting to use Testoor**
A team starts on the first day with the tests it has, keeps the tools it already uses, and gives the people who decide whether a new version of the program goes to its users a report they can read.

32. Testoor in your team. On the first day a team runs the tests it has as tours; in the following weeks it chooses the grade that it requires, makes Testoor run at each change to the program, and asks for a higher grade on the code where a mistake would cost most, such as the code that handles money.
33. Testoor beside other testing tools. Testing tools that programmers use every day, such as JUnit for the Java language and pytest for the Python language, have the same few parts: one runs the tests, one compares results, one measures how much of the code ran; this chapter says what Testoor does for each part, and shows Testoor working beside a tool that a team keeps.
34. A report for those who decide. One page says how much of a program its tours run, and at which grade, in words that a manager reads without knowing the code.

**Part X. How Testoor itself is tested**
A tool that judges tours must be checked too: Testoor's verdicts on cases whose right verdict a person decided are stored and compared each time Testoor's own code changes, and every example printed in this book was run by Testoor when the book was made.

35. How Testoor's verdicts are checked. The part of Testoor that gives verdicts is checked against the stored verdicts, so a change to Testoor that alters one verdict is seen immediately.
36. This book, run by Testoor. Every example in this book is a test that Testoor ran as a tour; the record of the run, printed in this chapter, says which examples ran, which claims were true, and on what date.

**Conclusion. An agent writes, a tour tests, a person reads and decides**
Testing agentic software has three roles, and this book has followed each one: an AI agent writes or changes the code, a tour tests it and leaves a record, and a person reads the record and decides.

**Appendices**
A. The ways of writing a test that Testoor reads
B. The commands: what to type for each thing Testoor does
C. The records that Testoor writes
D. Glossary: every term of this book, with the word used in Testoor's files
